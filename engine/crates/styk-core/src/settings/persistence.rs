//! Schema-1 transactions and the single-flight settings lane. All parsing and storage work runs off the interface.
use super::{Change, Error, put, string};
use crate::layout::store::SaveQueue;
use std::sync::Arc;
use styk_doc::{Obj, Value};
use styk_services::{
    Cancel, SpawnError, Spawner,
    storage::Storage,
    worker::{Worker, run_future},
};
pub const FILE: &str = "settings.json";
pub const LEGACY: &str = "editor-settings.json";
// Names from today's DEFAULT_EDITOR_SETTINGS; later typed groups extend this same owner.
const LEGACY_KEYS: &[&str] = &[
    "locale",
    "theme",
    "uiScale",
    "uiScaleMode",
    "touchInterface",
    "fingerDraw",
    "hotkeys",
    "timelineMode",
    "replaceKeyframesOnDrop",
    "showHandles",
    "showCamera",
    "showUnselectedHandles",
    "canvasGrid",
    "canvasZoomGesture",
    "smoothZoom",
    "marqueeSelection",
    "pasteDepth",
    "altDragDuplicate",
    "canvasGuideVertical",
    "canvasGuideHorizontal",
    "canvasGuidesLocked",
    "canvasGridSpacing",
    "canvasGridOpacity",
    "canvasGuideX",
    "canvasGuideY",
    "motionPaths",
    "motionPathRange",
    "motionPathLabels",
    "motionPathDots",
    "motionPathAllTargets",
    "motionPathJoints",
    "motionPathSpeed",
    "motionPathRelative",
    "motionPathFalloffRadius",
    "motionPathFalloffShape",
    "autoSizeHandles",
    "outlineHandles",
    "builderShowStaticHandles",
    "builderSmartSnapping",
    "builderHighlightSegment",
    "builderCanvasColor",
    "useBuilderCanvasColor",
    "builderOutlinerWidth",
    "handleSize",
    "onionCount",
    "onionAhead",
    "onionJoined",
    "onionOpacity",
    "onionBefore",
    "onionRangeBefore",
    "onionRangeAfter",
    "onionAfter",
    "onionStep",
    "onionFade",
    "onionTint",
    "onionBeforeColor",
    "onionAfterColor",
    "onionScope",
    "onionMode",
    "onionCamera",
    "onionShowOnTop",
    "onionTimelineMarkers",
    "autoKey",
    "loopPlayback",
    "fitViewOnPlayback",
    "playbackQuality",
    "autosaveSeconds",
    "inspectorSections",
    "exportPreferences",
    "showHomeOnStartup",
    "homeLayout",
    "homeSort",
];
pub const MAX_BYTES: usize = 1024 * 1024;
/// The sections of the file whose fields a change patches one by one (the rest of the file is kept as it is).
const SECTIONS: [&str; 5] = ["values", "view", "shortcuts", "extra", super::frontend::SECTION];

fn blank() -> Value {
    let mut file = Value::object(Obj::new());
    put(&mut file, "schema", Value::Num(1.));
    for key in SECTIONS {
        put(&mut file, key, Value::object(Obj::new()));
    }
    file
}
fn decode(bytes: &[u8]) -> Result<Value, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Invalid);
    }
    let value = styk_doc::json::parse(bytes).map_err(|_| Error::Invalid)?;
    if !value.is_object() {
        return Err(Error::Invalid);
    }
    Ok(value)
}
fn schema(value: &Value) -> Result<(), Error> {
    match value.get("schema").and_then(Value::as_f64) {
        Some(n) if n > 1. => Err(Error::NewerSchema),
        Some(1.) => Ok(()),
        _ => Err(Error::Invalid),
    }
}
fn merge(into: &mut Value, patch: &Value) {
    if let Some(entries) = patch.as_obj() {
        for (key, value) in entries.iter() {
            if SECTIONS.contains(&key.as_ref()) {
                let mut section = into.get(key).cloned().unwrap_or_else(|| Value::object(Obj::new()));
                if let Some(fields) = value.as_obj() {
                    for (name, value) in fields.iter() {
                        put(&mut section, name, value.clone());
                    }
                }
                put(into, key, section);
            } else if key.as_ref() != "schema" {
                put(into, key, value.clone());
            }
        }
    }
}
pub fn change_patch(change: &Change) -> Value {
    value_patch(change.id, change.new.clone())
}
fn value_patch(id: super::SettingId, value: Value) -> Value {
    let mut section = Value::object(Obj::new());
    put(&mut section, id.key(), value);
    let mut patch = Value::object(Obj::new());
    put(&mut patch, id.section(), section);
    patch
}

/// The same service is used by the app worker and tests with K-store's real LocalStorage.
pub struct Store {
    storage: Arc<dyn Storage>,
}
pub struct Loaded {
    pub envelope: Value,
    pub import: Option<Value>,
}
impl Store {
    pub fn new(storage: Arc<dyn Storage>) -> Self {
        Self { storage }
    }
    pub async fn load(&self) -> Result<Loaded, Error> {
        let read = self.storage.load(FILE, MAX_BYTES).await.map_err(|e| Error::Storage(e.to_string()))?;
        if let Some(bytes) = read {
            let envelope = decode(&bytes)?;
            // A future file is readable, but Settings and the transaction independently prohibit writes.
            if schema(&envelope) == Err(Error::Invalid) {
                return Err(Error::Invalid);
            }
            return Ok(Loaded { envelope, import: None });
        }
        let legacy = self.storage.load_legacy(LEGACY, MAX_BYTES).await.map_err(|e| Error::Storage(e.to_string()))?;
        let Some(bytes) = legacy else {
            return Ok(Loaded { envelope: blank(), import: None });
        };
        let envelope = convert_legacy(&decode(&bytes)?)?;
        Ok(Loaded { import: Some(envelope.clone()), envelope })
    }
}

/// Today's `editor-settings.json` as the native envelope: view memory, shortcuts, known values and the rest kept aside.
fn convert_legacy(old: &Value) -> Result<Value, Error> {
    {
        let mut envelope = blank();
        let mut values = Value::object(Obj::new());
        let mut view = Value::object(Obj::new());
        let mut extra = Value::object(Obj::new());
        for (key, value) in old.as_obj().ok_or(Error::Invalid)?.iter() {
            // Today's stored view preferences, kept separate from user settings. Unknown values stay intact.
            if key.as_ref() == "motionPaths" {
                continue;
            } // Session-only in the Settings design.
            // The native app has no tutorials and collects nothing: what an older version kept of them is read and dropped.
            if key.as_ref() == "tutorialsDone" || key.starts_with("telemetry") {
                continue;
            }
            let is_view = key.starts_with("onion")
                || key.starts_with("canvasGrid")
                || key.starts_with("canvasGuide")
                || key.starts_with("motionPath")
                || [
                    "autoKey",
                    "builderSmartSnapping",
                    "builderOutlinerWidth",
                    "inspectorSections",
                    "exportPreferences",
                    "homeLayout",
                    "homeSort",
                ]
                .contains(&key.as_ref());
            if key.as_ref() == "hotkeys" {
                put(&mut envelope, "shortcuts", value.clone());
            } else if is_view {
                put(&mut view, key, value.clone());
            } else if LEGACY_KEYS.contains(&key.as_ref()) {
                put(&mut values, key, value.clone());
            } else {
                put(&mut extra, key, value.clone());
            }
        }
        put(&mut envelope, "values", values);
        put(&mut envelope, "view", view);
        put(&mut envelope, "extra", extra);
        // Normalize the preferences this part consumes through the same typed owner as native changes.
        let mut normalized = super::Settings::default();
        normalized.loaded(envelope.clone());
        for &id in super::SettingId::ALL {
            if old.get(id.key()).is_some() {
                merge(&mut envelope, &value_patch(id, normalized.value(id)));
            }
        }
        let mut provenance = Value::object(Obj::new());
        put(&mut provenance, "from", string(LEGACY));
        put(&mut envelope, "imported", provenance);
        Ok(envelope)
    }
}

impl Store {
    pub async fn save(&self, patch: Value, cancel: &Cancel) -> Result<(), Error> {
        self.storage
            .update(
                FILE,
                MAX_BYTES,
                Box::new(move |old| {
                    let mut envelope = match old {
                        Some(bytes) => decode(bytes),
                        None => Ok(blank()),
                    }
                    .map_err(|_| "settings.invalid".to_string())?;
                    schema(&envelope).map_err(|error| {
                        if error == Error::NewerSchema { "settings.newerSchema" } else { "settings.invalid" }.to_string()
                    })?;
                    merge(&mut envelope, &patch);
                    Ok(styk_doc::json::to_string(&envelope).into_bytes())
                }),
                cancel,
            )
            .await
            .map_err(|e| {
                let message = e.to_string();
                if message.contains("settings.newerSchema") { Error::NewerSchema } else { Error::Storage(message) }
            })
    }
}
enum Request {
    Load,
    Save { patch: Value, cancel: Cancel },
}
pub enum Completion {
    Loaded(Result<Loaded, Error>),
    Saved(Result<(), Error>),
}
pub struct Persistence {
    worker: Worker<Request, Completion>,
    waiting: Option<Request>,
    queue: SaveQueue,
    pending: Value,
    flight: Value,
    cancel: Option<Cancel>,
    loaded: bool,
    read_only: bool,
    retry_at: Option<u64>,
    finishing: bool,
    finish_failed: bool,
}
impl Persistence {
    pub fn start(spawner: &dyn Spawner, storage: Arc<dyn Storage>, notify: Arc<dyn Fn() + Send + Sync>) -> Result<Self, SpawnError> {
        let store = Store::new(storage);
        let worker = Worker::start(
            spawner,
            "styk settings",
            move |request| match request {
                Request::Load => Completion::Loaded(run_future(store.load())),
                Request::Save { patch, cancel } => Completion::Saved(run_future(store.save(patch, &cancel))),
            },
            notify,
        )?;
        let mut lane = Self {
            worker,
            waiting: Some(Request::Load),
            queue: SaveQueue::default(),
            pending: Value::Null,
            flight: Value::Null,
            cancel: None,
            loaded: false,
            read_only: false,
            retry_at: None,
            finishing: false,
            finish_failed: false,
        };
        lane.queue.mark_changed(0);
        lane.queue.expedite(0);
        lane.queue.take_due(0);
        lane.submit(0);
        Ok(lane)
    }
    fn submit(&mut self, now: u64) {
        if let Some(request) = self.waiting.take() {
            self.waiting = self.worker.submit(request).err();
        }
        // A try-lock refusal may have no future worker completion; retain it and schedule admission again.
        self.retry_at = self.waiting.is_some().then_some(now.saturating_add(200));
    }
    pub fn changed(&mut self, change: &Change, now: u64) {
        self.patch(change_patch(change), now);
    }
    fn patch(&mut self, patch: Value, now: u64) {
        merge(&mut self.pending, &patch);
        // The worker serializes the typed patch. Settings has the design's own 1 MiB storage bound;
        // the shared queue supplies scheduling, not the layout file's smaller byte limit.
        self.queue.mark_changed(now);
    }
    pub fn flush(&mut self, now: u64) {
        self.queue.expedite(now);
    }
    /// The documents host has granted quit. As with layout, a refused final
    /// transaction leaves the last complete file for the next launch.
    pub fn finish(&mut self, now: u64) {
        self.finishing = true;
        self.flush(now);
    }
    pub fn deadline(&self) -> Option<u64> {
        if self.finish_failed { return None; }
        [self.retry_at, if !self.read_only { self.queue.deadline() } else { None }].into_iter().flatten().min()
    }
    pub fn idle(&self) -> bool {
        self.finish_failed || (self.loaded && (self.read_only || self.queue.idle()) && self.waiting.is_none())
    }
    pub fn read_only(&self) -> bool {
        self.read_only
    }
    pub fn poll(&mut self, now: u64) -> Option<Completion> {
        if self.finish_failed { return None; }
        let answer = self.worker.take();
        match &answer {
            Some(Completion::Loaded(Ok(loaded))) => {
                self.queue.complete(true, now);
                self.loaded = true;
                self.read_only = schema(&loaded.envelope) == Err(Error::NewerSchema);
                if let Some(import) = &loaded.import {
                    let edits = self.pending.clone();
                    self.pending = import.clone();
                    self.patch(edits, now);
                }
            }
            // A corrupt/unreadable file is not permission to replace it with defaults.
            Some(Completion::Loaded(Err(Error::Storage(_)))) => {
                self.queue.complete(false, now);
            }
            Some(Completion::Loaded(Err(_))) => {
                self.queue.complete(true, now);
                self.loaded = true;
                self.read_only = true;
            }
            Some(Completion::Saved(result)) => {
                self.cancel = None;
                if result.is_ok() {
                    // Remove only acknowledged values. Edits made while the write ran remain pending.
                    if let Some(sections) = self.flight.as_obj() {
                        for (section, sent) in sections.iter() {
                            if let Some(fields) = sent.as_obj() {
                                if let Some(current) = self.pending.make_obj().and_then(|v| v.get_mut(section)).and_then(Value::make_obj) {
                                    for (key, value) in fields.iter() {
                                        if current.get(key) == Some(value) {
                                            current.remove(key);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                self.queue.complete(result.is_ok(), now);
                if result == &Err(Error::NewerSchema) {
                    self.read_only = true;
                }
            }
            None => {}
        }
        if self.finishing {
            if matches!(&answer, Some(Completion::Loaded(Err(_)) | Completion::Saved(Err(_)))) {
                self.finish_failed = true;
                self.retry_at = None;
                return answer;
            }
            // A late load may create the legacy-import patch during the final drain.
            self.queue.expedite(now);
        }
        if !self.read_only && self.waiting.is_none() {
            if self.queue.take_due(now).is_some() {
                if !self.loaded {
                    self.waiting = Some(Request::Load);
                } else {
                    let patch = self.pending.clone();
                    self.flight = patch.clone();
                    let cancel = Cancel::new();
                    self.cancel = Some(cancel.clone());
                    self.waiting = Some(Request::Save { patch, cancel });
                }
            }
        }
        self.submit(now);
        answer
    }
}
impl Drop for Persistence {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}

#[cfg(test)]
mod import_tests {
    use super::*;

    #[test]
    fn front_end_preferences_are_saved_in_their_own_section_beside_the_rest_and_load_back() {
        use crate::settings::{SettingId, Settings};
        let storage = Arc::new(styk_services::storage::fake::MemoryStorage::default());
        storage.put(FILE, br#"{"schema":1,"values":{"theme":"dark"},"frontend":{"futureKey":7}}"#.to_vec());
        let store = Store::new(storage.clone());
        let mut settings = Settings::default();
        let hand = settings.set(SettingId::Hand, Value::str("left")).unwrap();
        let seen = settings.set(SettingId::HintsSeen, settings.with_word(SettingId::HintsSeen, "pose").unwrap()).unwrap();
        let mut patch = change_patch(&hand);
        merge(&mut patch, &change_patch(&seen));
        run_future(store.save(patch, &Cancel::new())).unwrap();
        let text = String::from_utf8(storage.get(FILE).unwrap()).unwrap();
        assert!(text.contains(r#""frontend":{"futureKey":7,"hand":"left","hintsSeen":["pose"]}"#), "{text}");
        assert!(text.contains(r#""values":{"theme":"dark"}"#), "{text}");
        let mut reloaded = Settings::default();
        reloaded.loaded(run_future(store.load()).unwrap().envelope);
        assert_eq!(reloaded.value(SettingId::Hand).as_str(), Some("left"));
        assert_eq!(crate::settings::text(&reloaded.value(SettingId::HintsSeen)), "pose");
        assert_eq!(reloaded.value(SettingId::Haptics), Value::Bool(true), "a key never set keeps its default");
    }

    #[test]
    fn an_older_settings_file_with_tutorials_and_telemetry_imports_without_them() {
        let old = styk_doc::json::parse(br#"{"theme":"dark","tutorialsDone":["first-figure"],"telemetryConsent":true,"loopPlayback":false}"#).unwrap();
        let envelope = convert_legacy(&old).unwrap();
        let text = styk_doc::json::to_string(&envelope);
        assert!(!text.contains("tutorialsDone") && !text.contains("telemetry"), "{text}");
        assert_eq!(envelope.path(&["values", "theme"]).and_then(Value::as_str), Some("dark"));
        assert_eq!(envelope.path(&["values", "loopPlayback"]).and_then(Value::as_bool), Some(false));
    }
}
