//! Saving and loading the palettes every picker shares (IN-068), on K-store's [`Storage`] and off the interface.
//!
//! - **Load at start.** The native file ([`FILE`]) first. Only when it is absent, today's data is imported once
//!   through [`Storage::load_legacy`] ([`LEGACY`], and Draw's old recent colours, [`LEGACY_BRUSHES`], as today's
//!   `load` reads them): the import is written to the native file in one transaction that refuses when another
//!   writer created it meanwhile (that file is loaded instead), keeping the legacy envelope's unknown fields. The
//!   legacy files are never written. An unreadable native file (damaged, not an object, too large) gives empty
//!   palettes and stays byte for byte until the person's next palette change replaces it. A storage error retries
//!   the load on the layout queue's backoff. No write is taken before the load settles.
//! - **Write on every change.** [`Persistence::changed`] takes the store's newest snapshot; one write at a time,
//!   coalesced on the layout [`SaveQueue`]'s debounce, newest last. Each write reads the file under the profile lock
//!   and replaces only the store's four fields, so unknown fields survive. A failed write keeps the snapshot and
//!   retries on the queue's backoff; as today (`Palette storage is optional`) nothing is shown.
//! - **Quit.** [`Persistence::finish`] is the final drain beside layout and Settings (`docs/native/recovery.md`,
//!   "Quit order"): no debounce, and a final refusal settles the lane with the last complete file kept. Session end
//!   drops the lane: its current transaction is cancelled and the worker retires without a join.

use std::sync::Arc;

use styk_doc::{Obj, Value};
use styk_services::{
    Cancel, SpawnError, Spawner,
    files::FileError,
    storage::Storage,
    worker::{Worker, run_future},
};

use super::palette::Store;
use crate::layout::store::{SAVE_DELAY_MS, SaveQueue};

/// The native file, in the native profile.
pub const FILE: &str = "colors.json";
/// Today's `stykanimate.colors.v1` value, as a migration source.
pub const LEGACY: &str = "stykanimate.colors.v1.json";
/// Today's `stykanimate.drawing-brushes.v1` value: only its recent colours are read, when [`LEGACY`] has none.
pub const LEGACY_BRUSHES: &str = "stykanimate.drawing-brushes.v1.json";
/// The bound of every read and write (the Settings file's).
pub const MAX_BYTES: usize = 1024 * 1024;
const LOAD_RETRY_LIMIT_MS: u64 = 10_000;
/// The import transaction's refusal when the native file appeared under the lock.
const EXISTS: &str = "palettes.exists";

/// What failed: the storage's own words (never shown; today's storage failures are silent).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl From<FileError> for Error {
    fn from(error: FileError) -> Error {
        Error(error.to_string())
    }
}

/// Where the loaded palettes came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Native,
    /// The native file could not be read as palettes: it is kept until the next change.
    Unreadable,
    /// Today's data, now written to the native file.
    Imported,
    /// Nothing stored anywhere.
    Nothing,
}

#[derive(Debug)]
pub struct Loaded {
    pub store: Store,
    pub source: Source,
}

fn decode(bytes: &[u8]) -> Option<Value> {
    styk_doc::json::parse(bytes).ok().filter(Value::is_object)
}

fn native(bytes: &[u8]) -> Loaded {
    match decode(bytes) {
        Some(saved) => Loaded { store: Store::from_value(&saved, None), source: Source::Native },
        None => Loaded { store: Store::default(), source: Source::Unreadable },
    }
}

/// `base` (an object, else a new one) with the snapshot's fields set over it: unknown fields keep their place.
fn envelope(base: Option<Value>, snapshot: &Value) -> Value {
    let mut out = base.filter(Value::is_object).unwrap_or_else(|| Value::object(Obj::new()));
    if let (Some(fields), Some(target)) = (snapshot.as_obj(), out.make_obj()) {
        for (key, value) in fields.iter() {
            target.set(key, value.clone());
        }
    }
    out
}

/// The file operations, run on the lane's worker (and by tests with K-store's real `LocalStorage`).
pub struct PaletteFile {
    storage: Arc<dyn Storage>,
}

impl PaletteFile {
    pub fn new(storage: Arc<dyn Storage>) -> PaletteFile {
        PaletteFile { storage }
    }

    pub async fn load(&self, cancel: &Cancel) -> Result<Loaded, Error> {
        match self.storage.load(FILE, MAX_BYTES).await {
            Ok(Some(bytes)) => return Ok(native(&bytes)),
            Ok(None) => {}
            Err(FileError::TooLarge) => return Ok(Loaded { store: Store::default(), source: Source::Unreadable }),
            Err(error) => return Err(error.into()),
        }
        let saved = match self.storage.load_legacy(LEGACY, MAX_BYTES).await {
            Ok(bytes) => bytes.and_then(|bytes| decode(&bytes)),
            // Today's `JSON.parse` of a damaged value gives empty palettes; an oversized one is the same.
            Err(FileError::TooLarge) => None,
            Err(error) => return Err(error.into()),
        };
        let has_recent = saved.as_ref().and_then(|saved| saved.get("recent")).is_some_and(|recent| recent.as_arr().is_some());
        // Today's migration is best effort (`catch { /* Nothing to migrate. */ }`).
        let brushes = if has_recent { None } else { self.storage.load_legacy(LEGACY_BRUSHES, MAX_BYTES).await.ok().flatten().and_then(|bytes| decode(&bytes)) };
        let store = Store::from_value(saved.as_ref().unwrap_or(&Value::Null), brushes.as_ref());
        if saved.is_none() && store.recent().is_empty() {
            return Ok(Loaded { store, source: Source::Nothing });
        }
        let bytes = styk_doc::json::to_string(&envelope(saved, &store.to_value())).into_bytes();
        let write = Box::new(move |old: Option<&[u8]>| if old.is_some() { Err(EXISTS.to_owned()) } else { Ok(bytes) });
        match self.storage.update(FILE, MAX_BYTES, write, cancel).await {
            Ok(()) => Ok(Loaded { store, source: Source::Imported }),
            // Another writer made the native file meanwhile: it wins, unchanged.
            Err(error) if error.to_string().contains(EXISTS) => match self.storage.load(FILE, MAX_BYTES).await {
                Ok(Some(bytes)) => Ok(native(&bytes)),
                Ok(None) => Err(Error("the palette file vanished".into())),
                Err(FileError::TooLarge) => Ok(Loaded { store: Store::default(), source: Source::Unreadable }),
                Err(error) => Err(error.into()),
            },
            Err(error) => Err(error.into()),
        }
    }

    /// One write of a snapshot ([`Store::to_value`]) over the file as it is under the lock.
    pub async fn save(&self, snapshot: Value, cancel: &Cancel) -> Result<(), Error> {
        let write = Box::new(move |old: Option<&[u8]>| Ok(styk_doc::json::to_string(&envelope(old.and_then(decode), &snapshot)).into_bytes()));
        self.storage.update(FILE, MAX_BYTES, write, cancel).await.map_err(Error::from)
    }
}

/// The lane's maintenance commands (`Command::Palettes`).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A worker answer may be ready, or a deadline passed.
    Wake { now: u64 },
    /// Final drain after document quit clearance: no debounce; a final refusal settles the lane.
    Finish { now: u64 },
    /// OS session end detaches the lane without extending its bound.
    Abandon,
}

enum Request {
    Load(Cancel),
    Save(Value, Cancel),
}

pub enum Completion {
    Loaded(Result<Loaded, Error>),
    Saved(Result<(), Error>),
}

/// The palettes' storage lane: one load, then ordered, coalesced writes of the store's snapshots.
pub struct Persistence {
    worker: Worker<Request, Completion>,
    /// A request the worker's exchange refused, retried at `retry_at`.
    waiting: Option<Request>,
    retry_at: Option<u64>,
    loaded: bool,
    load_in_flight: bool,
    load_due: Option<u64>,
    load_delay: u64,
    queue: SaveQueue,
    /// The newest snapshot not yet sent (present exactly when the queue has a pending write).
    pending: Option<Value>,
    /// The snapshot being written.
    flight: Option<Value>,
    cancel: Option<Cancel>,
    finishing: bool,
    /// A final failure settled the lane: nothing more runs.
    settled: bool,
}

impl Persistence {
    pub fn start(spawner: &dyn Spawner, storage: Arc<dyn Storage>, notify: Arc<dyn Fn() + Send + Sync>) -> Result<Persistence, SpawnError> {
        let file = PaletteFile::new(storage);
        let worker = Worker::start(
            spawner,
            "styk palettes",
            move |request| match request {
                Request::Load(cancel) => Completion::Loaded(run_future(file.load(&cancel))),
                Request::Save(snapshot, cancel) => Completion::Saved(run_future(file.save(snapshot, &cancel))),
            },
            notify,
        )?;
        let mut lane = Persistence {
            worker,
            waiting: None,
            retry_at: None,
            loaded: false,
            load_in_flight: false,
            load_due: Some(0),
            load_delay: SAVE_DELAY_MS,
            queue: SaveQueue::default(),
            pending: None,
            flight: None,
            cancel: None,
            finishing: false,
            settled: false,
        };
        lane.schedule(0);
        Ok(lane)
    }

    /// The load settled: writes are taken from now on.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// The store changed: its newest snapshot replaces any pending one. Refused (dropped) before the load settles.
    pub fn changed(&mut self, snapshot: Value, now: u64) {
        if !self.loaded || self.settled {
            return;
        }
        self.pending = Some(snapshot);
        self.queue.mark_changed(now);
    }

    /// The documents host granted quit: the pending write (or a load still waiting) runs now.
    pub fn finish(&mut self, now: u64) {
        self.finishing = true;
        self.queue.flush(now);
        if !self.loaded && !self.load_in_flight {
            self.load_due = Some(now);
        }
    }

    /// When the runtime must wake: a debounce, a retry or a refused admission. `None` while a worker answer is the wake.
    pub fn deadline(&self) -> Option<u64> {
        if self.settled {
            return None;
        }
        let load = (!self.loaded && !self.load_in_flight).then_some(self.load_due).flatten();
        let save = self.loaded.then(|| self.queue.deadline()).flatten();
        [self.retry_at, load, save].into_iter().flatten().min()
    }

    /// Nothing is pending or in flight (or a final failure settled the lane).
    pub fn idle(&self) -> bool {
        self.settled || (self.loaded && self.queue.idle() && self.waiting.is_none())
    }

    /// Takes the worker's answer, if any, and starts the next due request.
    pub fn poll(&mut self, now: u64) -> Option<Completion> {
        if self.settled {
            return None;
        }
        let answer = self.worker.take();
        match &answer {
            Some(Completion::Loaded(result)) => {
                self.load_in_flight = false;
                self.cancel = None;
                if result.is_ok() {
                    self.loaded = true;
                } else if self.finishing {
                    self.settle();
                    return answer;
                } else {
                    self.load_due = Some(now.saturating_add(self.load_delay));
                    self.load_delay = (self.load_delay * 2).min(LOAD_RETRY_LIMIT_MS);
                }
            }
            Some(Completion::Saved(result)) => {
                self.cancel = None;
                let flight = self.flight.take();
                if result.is_err() {
                    if self.finishing {
                        // The last complete file stays; a final refusal never retries.
                        self.settle();
                        return answer;
                    }
                    // A newer snapshot supersedes the failed one; otherwise the failed one is retried.
                    if self.pending.is_none() {
                        self.pending = flight;
                    }
                }
                self.queue.complete(result.is_ok(), now);
            }
            None => {}
        }
        self.schedule(now);
        answer
    }

    fn settle(&mut self) {
        self.settled = true;
        self.retry_at = None;
        self.pending = None;
        self.queue.abandon();
    }

    fn schedule(&mut self, now: u64) {
        if self.waiting.is_none() {
            if !self.loaded {
                if !self.load_in_flight && self.load_due.is_some_and(|due| due <= now) {
                    self.load_due = None;
                    self.load_in_flight = true;
                    let cancel = Cancel::new();
                    self.cancel = Some(cancel.clone());
                    self.waiting = Some(Request::Load(cancel));
                }
            } else if self.queue.take_due(now).is_some() {
                if let Some(snapshot) = self.pending.take() {
                    self.flight = Some(snapshot.clone());
                    let cancel = Cancel::new();
                    self.cancel = Some(cancel.clone());
                    self.waiting = Some(Request::Save(snapshot, cancel));
                } else {
                    self.queue.complete(true, now);
                }
            }
        }
        if let Some(request) = self.waiting.take() {
            self.waiting = self.worker.submit(request).err();
        }
        // A refused exchange may have no later worker answer: admission is retried on a deadline.
        self.retry_at = self.waiting.is_some().then_some(now.saturating_add(SAVE_DELAY_MS));
    }
}

impl Drop for Persistence {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}
