//! Bounded, nonblocking frame requests. See `docs/native/frames.md`.
//!
//! The interface owns only small requests and tickets. Workers own all dense
//! frames; presentation borrows a ready list for the duration of one callback.
//! Closing never joins a thread or destroys the document/cache on the caller.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use styk_engine::frame_builder::{FrameBuilder, Options};
use styk_engine::{FrameData, Generation};
use styk_services::{Clock, SpawnError, Spawner};

use crate::engine::Onion;

pub const LOOKAHEAD: usize = 48;
pub const ONIONS: usize = 48;
pub const PREVIEWS: usize = 8;
pub const THUMBNAILS: usize = 8;
/// Frames built ahead around the one on show, on a spare worker, so a step, a seek or a scrub to a frame near it is
/// already built. Each frame has the slot of its tick modulo this, so moving the playhead by one keeps the others.
pub const NEARBY: usize = 10;
/// Frames ahead by tick use the first eight slots; the last two hold the playhead and the next frame as playback draws
/// them, so Play starts from frames already built.
const AHEAD: usize = 8;
const SLOTS: usize = 1 + LOOKAHEAD + ONIONS + PREVIEWS + THUMBNAILS + NEARBY;
const MAX_HIDDEN: usize = 65_536;

/// K-doc supplies this seam. Snapshot and picture access run ONLY on workers. Return the immutable
/// generation for exactly this revision/resource epoch, or None; do not hold a
/// store lock while preparing it. A resource epoch changes when mutable image
/// or cel bounds change without a document edit.
pub trait FrameDocument: Send + Sync {
    fn snapshot(&self, revision: u64, resource_epoch: u64) -> Option<Arc<Generation>>;
    /// Sources published outside the document host expose a cheap receipt for retry admission.
    /// Read on the interface: an atomic stamp only, never a generation load or a blocking lock.
    fn publication_receipt(&self) -> Option<u64> { None }
    /// The document's existing picture service, with its workers already running.
    /// Only the paint worker calls this; no decoder is constructed by the view.
    fn picture_engine(&self) -> Option<styk_engine::Engine> {
        None
    }
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Stage,
    Playback,
    Nearby,
    Onion,
    Preview,
    Thumbnail,
}

/// A consumer's stable identity, not a new queue node per pointer move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consumer {
    Stage,
    Playback(u8),
    Onion(u8),
    Preview(u8),
    Thumbnail(u8),
    Nearby(u8),
}

impl Consumer {
    fn slot(self) -> Option<usize> {
        match self {
            Self::Stage => Some(0),
            Self::Playback(i) if usize::from(i) < LOOKAHEAD => Some(1 + usize::from(i)),
            Self::Onion(i) if usize::from(i) < ONIONS => Some(1 + LOOKAHEAD + usize::from(i)),
            Self::Preview(i) if usize::from(i) < PREVIEWS => {
                Some(1 + LOOKAHEAD + ONIONS + usize::from(i))
            }
            Self::Thumbnail(i) if usize::from(i) < THUMBNAILS => {
                Some(1 + LOOKAHEAD + ONIONS + PREVIEWS + usize::from(i))
            }
            Self::Nearby(i) if usize::from(i) < NEARBY => Some(1 + LOOKAHEAD + ONIONS + PREVIEWS + THUMBNAILS + usize::from(i)),
            _ => None,
        }
    }
    fn priority(self) -> Priority {
        match self {
            Self::Stage => Priority::Stage,
            Self::Playback(_) => Priority::Playback,
            Self::Onion(_) => Priority::Onion,
            Self::Preview(_) => Priority::Preview,
            Self::Thumbnail(_) => Priority::Thumbnail,
            Self::Nearby(_) => Priority::Nearby,
        }
    }
}

/// Inputs to world-space preparation. Navigation belongs exclusively to the painter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    pub scene: Options,
}

impl Inputs {
    fn valid(&self) -> bool {
        self.scene.hidden_uids.capacity() <= MAX_HIDDEN
            && self.scene.onions.len() <= ONIONS
            && self.scene.onions.capacity() <= ONIONS.next_power_of_two()
            && self.scene.translations.capacity() <= MAX_HIDDEN
            && self
                .scene
                .translations
                .iter()
                .all(|(_, offset)| offset.iter().all(|v| v.is_finite()))
            && self
                .scene
                .onions
                .iter()
                .try_fold(self.scene.hidden_uids.capacity(), |n, o| {
                    n.checked_add(o.hidden_uids.capacity())
                })
                .is_some_and(|n| n <= MAX_HIDDEN)
            && self.scene.onions.iter().all(|o| {
                o.tick.is_finite()
                    && o.tick >= 0.0
                    && o.opacity.is_finite()
                    && (0.0..=1.0).contains(&o.opacity)
            })
    }

    fn retained_bytes(&self) -> usize {
        // Validated capacities also bound queued metadata. Shared view inputs
        // count once per entry conservatively, as shared glyphs/effects do.
        std::mem::size_of::<Self>()
            + 2 * std::mem::size_of::<usize>()
            + self.scene.hidden_uids.capacity() * std::mem::size_of::<u32>()
            + self.scene.translations.capacity() * std::mem::size_of::<(u32, [f64; 2])>()
            + self.scene.onions.capacity() * std::mem::size_of::<Onion>()
            + self
                .scene
                .onions
                .iter()
                .map(|onion| onion.hidden_uids.capacity() * std::mem::size_of::<u32>())
                .sum::<usize>()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub document: u64,
    pub revision: u64,
    pub resource_epoch: u64,
    pub tick: f64,
    pub inputs: Arc<Inputs>,
}

impl Key {
    /// Hash metadata once at request admission, outside the queue lock. Equality
    /// still resolves collisions on workers; readiness uses only the issued id.
    fn fingerprint(&self) -> u64 {
        fn number(hash: &mut DefaultHasher, value: f64) {
            (if value == 0.0 { 0 } else { value.to_bits() }).hash(hash);
        }
        let Self {
            document,
            revision,
            resource_epoch,
            tick,
            inputs,
        } = self;
        let Options {
            hidden_uids,
            effects,
            camera,
            clip_to_canvas,
            background,
            translations,
            onions,
            shown,
            handles,
        } = &inputs.scene;
        let mut hash = DefaultHasher::new();
        (document, revision, resource_epoch).hash(&mut hash);
        number(&mut hash, *tick);
        (hidden_uids, effects, camera, clip_to_canvas, background).hash(&mut hash);
        translations.len().hash(&mut hash);
        for (uid, offset) in translations {
            uid.hash(&mut hash);
            for value in offset {
                number(&mut hash, *value);
            }
        }
        shown.as_ref().map(|shown| shown.serial).hash(&mut hash);
        handles.hash(&mut hash);
        onions.len().hash(&mut hash);
        for Onion {
            tick,
            opacity,
            tint,
            on_top,
            hidden_uids,
        } in onions
        {
            number(&mut hash, *tick);
            number(&mut hash, *opacity);
            (tint, on_top, hidden_uids).hash(&mut hash);
        }
        hash.finish()
    }
}

#[cfg(test)]
thread_local! {
    static FULL_KEY_COMPARISONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn keys_equal(a: &Key, b: &Key) -> bool {
    #[cfg(test)]
    FULL_KEY_COMPARISONS.with(|count| count.set(count.get() + 1));
    a == b
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub workers: usize,
    /// Hard limit on retained ready draw-list allocations, including capacity,
    /// effect stacks and glyph slices. Preparation scratch is engine-owned.
    pub cache_bytes: usize,
    pub lookahead_bytes: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            workers: 3,
            cache_bytes: 128 << 20,
            lookahead_bytes: 32 << 20,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Closed,
    InvalidRequest,
    IdentityExhausted,
    RevisionUnavailable,
    Accounting,
    Budget { required: usize, limit: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pending,
    Busy,
    Evicted,
    Ready,
    Failed(Error),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub cached_frames: usize,
    pub cached_bytes: usize,
    pub queued: usize,
    pub inflight: usize,
    pub prepared: u64,
    pub cache_hits: u64,
    pub discarded: u64,
}

/// Borrowed only while submitting a draw. Do not clone/retain the list's dense
/// fields; a presenter retains its own GPU resource, not a CPU frame lease.
pub struct Ready<'a> {
    pub key: &'a Key,
    pub list: &'a styk_eval::drawlist::DrawList,
    pub camera: Option<styk_eval::doc::Camera>,
    pub background: (u32, u32, f64),
    pub prepare_ms: f32,
    pub latency: Duration,
}

#[derive(Clone)]
struct Request {
    key: Key,
    fingerprint: u64,
    slot: usize,
    priority: Priority,
    stamp: u64,
    epoch: u64,
    submitted: Duration,
}

/// Playback frames this near the playhead (the next two, `Playback(0)` and `Playback(1)`) are what playback shows next;
/// those after them are built ahead.
const NEAR_PLAYBACK: usize = 2;

impl Request {
    /// Built ahead of need: around a still playhead, or playback frames past the next two. A pool never gives all its
    /// workers to these (`State::next_demand`).
    fn speculative(&self) -> bool {
        self.priority == Priority::Nearby || (self.priority == Priority::Playback && self.slot > NEAR_PLAYBACK)
    }
}

struct Entry {
    key: Key,
    fingerprint: u64,
    /// The joint handles made with the frame, when its inputs asked for them.
    handles: Option<Arc<styk_eval::picking::Handles>>,
    /// The creating request's checked, document-lifetime-unique serial.
    id: u64,
    epoch: u64,
    frame: FrameData,
    bytes: usize,
    used: u64,
    priority: Priority,
    latency: Duration,
}

#[derive(Clone)]
struct Demand {
    request: Request,
    queued: bool,
}

#[derive(Clone, Copy)]
struct ReadyTicket {
    index: usize,
    id: u64,
}

#[derive(Clone, Copy)]
struct Outcome {
    stamp: u64,
    status: Status,
    ready: Option<ReadyTicket>,
}

impl Default for Outcome {
    fn default() -> Self {
        Self {
            stamp: 0,
            status: Status::Pending,
            ready: None,
        }
    }
}

struct State {
    source: Option<Arc<dyn FrameDocument>>,
    /// The stage request whose frame is `outcome[0]`: the newest stage frame that was completed, which may be older
    /// than the newest demand (a newer demand does not throw away a frame being built; it is shown on the way).
    stage_ready: Option<Request>,
    /// The requests being built now. A demand for a key already being built waits for it instead of building it again.
    building: Vec<Request>,
    /// How many of them are frames built ahead ([`Consumer::Nearby`]): at most one worker fewer than the pool, so a
    /// demand of the stage always finds a worker.
    speculating: usize,
    // Retain current demand after preparation: its playback slot is the nearest-
    // first order, including a wrapped range. No second playhead is inferred.
    demands: Vec<Option<Demand>>,
    outcome: Vec<Outcome>,
    cache: Vec<Entry>,
    stats: Stats,
    serial: u64,
}

impl State {
    /// Worker-only collision check. The interface never compares full keys.
    /// The demand a worker takes next: the most urgent one queued, while one worker always stays free of speculative
    /// builds (frames ahead around a still playhead, playback frames past the next two). The stage's own demand and the
    /// next frames of playback are often frames already built, answered in microseconds: they must never wait behind a
    /// pool busy building frames far ahead, or playback misses its refresh (a 60 Hz display lost 6 to 9 frames of 63).
    fn next_demand(&self, workers: usize) -> Option<usize> {
        let speculate = self.speculating < workers.saturating_sub(1);
        self.demands
            .iter()
            .enumerate()
            .filter_map(|(slot, d)| d.as_ref().filter(|d| d.queued && (speculate || !d.request.speculative())).map(|d| (d.request.priority, slot)))
            .min()
            .map(|(_, slot)| slot)
    }

    fn find(&self, request: &Request) -> Option<usize> {
        self.cache.iter().position(|entry| {
            entry.fingerprint == request.fingerprint && keys_equal(&entry.key, &request.key)
        })
    }

    /// Whether a completed stage request may become `outcome[0]`: only one at least as new as the one there, so the
    /// stage's frames arrive in the order they were asked for. Every other slot publishes its newest request only.
    fn publishes(&self, request: &Request) -> bool {
        request.slot != 0 || request.stamp >= self.outcome[0].stamp
    }

    fn unbuild(&mut self, request: &Request) {
        if let Some(at) = self.building.iter().position(|b| b.slot == request.slot && b.stamp == request.stamp) {
            self.building.swap_remove(at);
            if request.speculative() {
                self.speculating -= 1;
            }
        }
    }

    /// Demands that wait for the frame `request` was building for its own consumer (taken from the queue, not being
    /// built, not yet answered, the same key).
    fn waiters(&self, request: &Request, shared: &Shared) -> Vec<Request> {
        self.demands
            .iter()
            .flatten()
            .filter(|d| {
                !d.queued
                    && d.request.slot != request.slot
                    && d.request.fingerprint == request.fingerprint
                    && self.outcome[d.request.slot].stamp != d.request.stamp
                    && !self.building.iter().any(|b| b.slot == d.request.slot && b.stamp == d.request.stamp)
                    && shared.current(&d.request)
                    && keys_equal(&d.request.key, &request.key)
            })
            .map(|d| d.request.clone())
            .collect()
    }

    /// The frame the waiters waited for is in the cache at `index`.
    fn answer(&mut self, waiters: &[Request], index: usize, shared: &Shared) {
        for waiter in waiters {
            if self.publishes(waiter) {
                self.publish_ready(waiter, index);
                shared.supersede(waiter);
            }
        }
    }

    /// The frame the waiters waited for was not kept: they go back to the queue. True when one did.
    fn requeue(&mut self, waiters: &[Request]) -> bool {
        let mut any = false;
        for waiter in waiters {
            if let Some(demand) = self.demands[waiter.slot].as_mut().filter(|d| d.request.stamp == waiter.stamp) {
                demand.queued = true;
                any = true;
            }
        }
        any
    }

    fn publish_ready(&mut self, request: &Request, index: usize) {
        if request.slot == 0 {
            self.stage_ready = Some(request.clone());
        }
        self.outcome[request.slot] = Outcome {
            stamp: request.stamp,
            status: Status::Ready,
            ready: Some(ReadyTicket {
                index,
                id: self.cache[index].id,
            }),
        };
    }

    /// Move metadata and repair scalar locators on a worker. The returned dense
    /// payload is retired only after releasing the queue lock.
    fn remove(&mut self, index: usize) -> Entry {
        let removed = self.cache.swap_remove(index);
        self.stats.cached_bytes -= removed.bytes;
        if let Some(moved) = self.cache.get(index) {
            for outcome in &mut self.outcome {
                if let Some(ticket) = &mut outcome.ready
                    && ticket.id == moved.id
                {
                    ticket.index = index;
                }
            }
        }
        removed
    }

    fn matches(entry: &Entry, request: &Request, shared: &Shared) -> bool {
        shared.current(request)
            && entry.fingerprint == request.fingerprint
            && keys_equal(&entry.key, &request.key)
    }

    fn protected(&self, entry: &Entry, shared: &Shared) -> bool {
        self.demands[0]
            .as_ref()
            .is_some_and(|demand| Self::matches(entry, &demand.request, shared))
            || self.outcome[0].ready.is_some_and(|ticket| ticket.id == entry.id)
    }

    fn playback_rank(&self, entry: &Entry, shared: &Shared) -> usize {
        self.demands[1..=LOOKAHEAD]
            .iter()
            .enumerate()
            .find(|(_, demand)| {
                demand
                    .as_ref()
                    .is_some_and(|d| Self::matches(entry, &d.request, shared))
            })
            .map_or(usize::MAX, |(rank, _)| rank)
    }

    fn playback_bytes(&self) -> usize {
        self.cache
            .iter()
            .filter(|entry| entry.priority == Priority::Playback)
            .map(|entry| entry.bytes)
            .sum()
    }

    fn maintain(&mut self, shared: &Shared) -> Vec<Entry> {
        let mut retired = Vec::new();
        let epoch = shared.epoch.load(Ordering::Acquire);
        let mut index = 0;
        while index < self.cache.len() {
            if self.cache[index].epoch != epoch {
                retired.push(self.remove(index));
            } else {
                index += 1;
            }
        }
        for entry in &mut self.cache {
            let priority = self
                .demands
                .iter()
                .flatten()
                .filter(|d| Self::matches(entry, &d.request, shared))
                .map(|d| d.request.priority)
                .min();
            if let Some(priority) = priority {
                entry.priority = priority;
            } else if entry.priority == Priority::Stage {
                entry.priority = Priority::Thumbnail;
            }
        }
        let limit = shared.lookahead_bytes.load(Ordering::Acquire);
        while self.playback_bytes() > limit {
            let victim = self
                .cache
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.priority == Priority::Playback)
                .max_by_key(|(_, entry)| {
                    (
                        self.playback_rank(entry, shared),
                        std::cmp::Reverse(entry.used),
                    )
                })
                .map(|(index, _)| index);
            let Some(victim) = victim else {
                break;
            };
            retired.push(self.remove(victim));
        }
        retired
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    closed: AtomicBool,
    epoch: AtomicU64,
    tokens: [AtomicU64; SLOTS],
    lookahead_bytes: AtomicUsize,
    /// The bytes of a playback frame of this document, as the workers last measured them (a running average; 0 before
    /// the first): the lookahead asks for no more frames than its budget holds. The stage's own frames carry handles and
    /// are larger; they are not counted.
    frame_bytes: AtomicUsize,
    cache_bytes: usize,
    reuse_bytes: usize,
    clock: Arc<dyn Clock>,
    progress: AtomicU64,
    /// Stage requests older than this are obsolete: a newer stage frame was completed, or the stage was cancelled.
    /// Newer ones stay valid until then even when a newer demand replaced them, so a frame being built is finished.
    stage_floor: AtomicU64,
    wake: Wake,
    workers: usize,
    /// The document's playable ticks, once a worker has seen its generation (0 before): frames built ahead stop there.
    playable: AtomicU64,
    /// Woken with every completion, on the worker that completed: the paint worker listens here, so a finished frame
    /// reaches it without waiting for the interface's next turn or for its own timer.
    listener: Mutex<Option<Wake>>,
}

/// One document lifetime and a bounded pool. K-doc owns this beside its session;
/// the host chooses worker counts within its application-wide CPU budget.
pub struct Frames {
    shared: Arc<Shared>,
    document: u64,
    revision: u64,
    resource_epoch: u64,
    serial: u64,
    wanted: Vec<Option<Request>>,
    dirty: [bool; SLOTS],
}

impl Frames {
    /// A small ticket for the stage's paint worker, never a CPU frame lease on
    /// the interface. Full-key checks and dense ownership stay on workers.
    /// The one listener woken, on a worker, whenever a frame completes. Replacing it drops the one before.
    pub(crate) fn listen(&self, wake: Wake) {
        if let Ok(mut listener) = self.shared.listener.lock() {
            *listener = Some(wake);
        }
    }

    pub(crate) fn stage_ticket(&self) -> Option<WorkerTicket> {
        self.wanted[0].as_ref().map(|request| WorkerTicket {
            shared: self.shared.clone(),
            request: request.clone(),
        })
    }
    #[allow(clippy::too_many_arguments)] // The host supplies document identity and services once.
    pub fn new(
        document: u64,
        revision: u64,
        resource_epoch: u64,
        source: &Arc<dyn FrameDocument>,
        config: Config,
        spawner: &dyn Spawner,
        clock: Arc<dyn Clock>,
        wake: Wake,
    ) -> Result<Self, SpawnError> {
        if !(1..=8).contains(&config.workers) {
            return Err(SpawnError("frame pool needs 1 to 8 workers".into()));
        }
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                source: Some(source.clone()),
                stage_ready: None,
                building: Vec::new(),
                speculating: 0,
                demands: vec![None; SLOTS],
                outcome: vec![Outcome::default(); SLOTS],
                cache: Vec::with_capacity(SLOTS),
                stats: Stats::default(),
                serial: 0,
            }),
            changed: Condvar::new(),
            closed: AtomicBool::new(false),
            epoch: AtomicU64::new(1),
            listener: Mutex::new(None),
            tokens: std::array::from_fn(|_| AtomicU64::new(0)),
            lookahead_bytes: AtomicUsize::new(config.lookahead_bytes.min(config.cache_bytes)),
            frame_bytes: AtomicUsize::new(0),
            cache_bytes: config.cache_bytes,
            reuse_bytes: config.cache_bytes / config.workers.max(1),
            clock,
            progress: AtomicU64::new(0),
            stage_floor: AtomicU64::new(0),
            workers: config.workers,
            playable: AtomicU64::new(0),
            wake,
        });
        for _ in 0..config.workers {
            let worker = shared.clone();
            if let Err(error) = spawner.spawn("styk-frames", Box::new(move || worker.run())) {
                shared.closed.store(true, Ordering::Release);
                shared.changed.notify_all();
                return Err(error);
            }
        }
        Ok(Self {
            shared,
            document,
            revision,
            resource_epoch,
            serial: 0,
            wanted: vec![None; SLOTS],
            dirty: [false; SLOTS],
        })
    }

    /// The document revision the requests are made for.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// A new revision or resource state immediately invalidates every ticket,
    /// even if the worker is holding its queue lock. No engine/store read here.
    pub fn revise(&mut self, revision: u64, resource_epoch: u64) -> Result<(), Error> {
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if (revision, resource_epoch) == (self.revision, self.resource_epoch) {
            return Ok(());
        }
        let epoch = self
            .shared
            .epoch
            .load(Ordering::Relaxed)
            .checked_add(1)
            .ok_or(Error::IdentityExhausted)?;
        self.shared.epoch.store(epoch, Ordering::Release);
        self.revision = revision;
        self.resource_epoch = resource_epoch;
        for slot in 0..SLOTS {
            self.cancel_slot(slot);
        }
        self.flush();
        Ok(())
    }

    /// The document was republished at the same revision with other content (a drag in progress): every ticket and
    /// frame made so far is obsolete, as on a new revision.
    pub fn republish(&mut self) -> Result<(), Error> {
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        let epoch = self.shared.epoch.load(Ordering::Relaxed).checked_add(1).ok_or(Error::IdentityExhausted)?;
        self.shared.epoch.store(epoch, Ordering::Release);
        for slot in 0..SLOTS {
            self.cancel_slot(slot);
        }
        self.flush();
        Ok(())
    }

    /// Latest wins within one consumer. Stage has its own reserved slot and can
    /// never be displaced by previews. Busy admission stays in the local outbox.
    pub fn request(
        &mut self,
        consumer: Consumer,
        tick: f64,
        inputs: Arc<Inputs>,
    ) -> Result<Key, Error> {
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        let slot = consumer.slot().ok_or(Error::InvalidRequest)?;
        if !tick.is_finite() || tick < 0.0 || !inputs.valid() {
            return Err(Error::InvalidRequest);
        }
        let key = Key {
            document: self.document,
            revision: self.revision,
            resource_epoch: self.resource_epoch,
            tick: if tick == 0.0 { 0.0 } else { tick },
            inputs,
        };
        let fingerprint = key.fingerprint();
        if let Some(wanted) = &self.wanted[slot]
            && wanted.fingerprint == fingerprint
            && keys_equal(&wanted.key, &key)
        {
            let retry = self.shared.state.try_lock().ok().is_some_and(|state| {
                let outcome = state.outcome[slot];
                outcome.stamp == wanted.stamp && (matches!(outcome.status, Status::Evicted | Status::Failed(_))
                    || (outcome.status == Status::Ready && outcome.ready.is_none_or(|ticket|
                        state.cache.get(ticket.index).is_none_or(|entry|entry.id != ticket.id))))
            });
            if !retry { return Ok(wanted.key.clone()); }
        }
        self.serial = self.serial.checked_add(1).ok_or(Error::IdentityExhausted)?;
        let request = Request {
            fingerprint,
            key: key.clone(),
            slot,
            priority: consumer.priority(),
            stamp: self.serial,
            epoch: self.shared.epoch.load(Ordering::Acquire),
            submitted: self.shared.clock.now(),
        };
        self.shared.tokens[slot].store(request.stamp, Ordering::Release);
        self.wanted[slot] = Some(request);
        self.dirty[slot] = true;
        self.flush();
        Ok(key)
    }

    /// Builds the frames around `tick` ahead (and, with `playback`, the playhead and the next frame as playback draws
    /// them), on a spare worker and below every other demand but onion skins,
    /// previews and thumbnails: two before it and five after. A frame keeps its slot while it stays near the
    /// playhead, so moving by one frame keeps what is being built. Stops at the document's last frame.
    pub fn around(&mut self, tick: f64, inputs: Arc<Inputs>, playback: Option<Arc<Inputs>>) -> Result<(), Error> {
        if !tick.is_finite() || tick < 0.0 || tick.fract() != 0.0 {
            return Ok(());
        }
        let playable = self.shared.playable.load(Ordering::Acquire);
        for offset in [1i64, -1, 2, 3, -2, 4, 5] {
            let at = tick as i64 + offset;
            if at < 0 || (playable > 0 && at as u64 >= playable) {
                continue;
            }
            let slot = at.rem_euclid(AHEAD as i64) as u8;
            self.request(Consumer::Nearby(slot), at as f64, inputs.clone())?;
        }
        if let Some(playback) = playback {
            for (slot, at) in [(AHEAD, tick as u64), (AHEAD + 1, tick as u64 + 1)] {
                if playable == 0 || at < playable {
                    self.request(Consumer::Nearby(slot as u8), at as f64, playback.clone())?;
                }
            }
        }
        Ok(())
    }

    pub fn cancel(&mut self, consumer: Consumer) -> Result<(), Error> {
        let slot = consumer.slot().ok_or(Error::InvalidRequest)?;
        self.cancel_slot(slot);
        self.flush();
        Ok(())
    }

    fn cancel_slot(&mut self, slot: usize) {
        if slot == 0 {
            // Every stage request made so far is obsolete; the next one is newer than all of them.
            self.shared.stage_floor.fetch_max(self.serial.saturating_add(1), Ordering::AcqRel);
        }
        self.shared.tokens[slot].store(0, Ordering::Release);
        self.wanted[slot] = None;
        self.dirty[slot] = true;
    }

    /// Retry once on an event-loop turn (including an EngineProgress wake).
    /// False means the latest requests are still retained here, never lost.
    pub fn flush(&mut self) -> bool {
        // Progress may arrive while a worker holds the queue. An empty outbox
        // needs no admission and must not turn that contention into another wake.
        if !self.dirty.iter().any(|dirty| *dirty) { return true; }
        let Ok(mut state) = self.shared.state.try_lock() else {
            // A queue owner may go idle without completing a frame. Schedule an
            // interface retry even then; the outbox alone is not a wakeup.
            (self.shared.wake)();
            return false;
        };
        let mut queued = 0;
        for slot in 0..SLOTS {
            if self.dirty[slot] {
                state.demands[slot] = self.wanted[slot].clone().map(|request| Demand {
                    request,
                    queued: true,
                });
                queued += usize::from(state.demands[slot].is_some());
                self.dirty[slot] = false;
            }
        }
        drop(state);
        // As many workers as there are new demands: waking the whole pool for one demand only makes the others
        // contend for the queue the interface reads.
        for _ in 0..queued.clamp(1, self.shared.workers) {
            self.shared.changed.notify_one();
        }
        true
    }

    /// Queue the half-open playback range ahead of the playhead. Actual retained
    /// bytes, not a frame-size estimate, enforce the separate lookahead budget.
    #[allow(clippy::too_many_arguments)] // One replacement of a timeline's speculative range.
    pub fn lookahead(
        &mut self,
        start: u32,
        range: std::ops::Range<u32>,
        looping: bool,
        count: usize,
        bytes: usize,
        inputs: Arc<Inputs>,
    ) -> Result<usize, Error> {
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(Error::Closed);
        }
        if !inputs.valid() {
            return Err(Error::InvalidRequest);
        }
        let limit = bytes.min(self.shared.cache_bytes);
        if self.shared.lookahead_bytes.swap(limit, Ordering::AcqRel) != limit {
            // Budget maintenance still needs a worker even when all requests match.
            self.shared.changed.notify_all();
        }
        // No more frames than the budget holds at the size this document's frames are: asking for more only made the
        // workers build frames the budget then refused or evicted, and build them again on the next turn, while the frame
        // playback showed next waited (a scene of 1,500 figures a frame buffered for over 100 ms at 7 fps).
        let frame = self.shared.frame_bytes.load(Ordering::Relaxed);
        let count = if frame > 0 { count.min((limit / frame).max(2)) } else { count };
        let span = range.end.saturating_sub(range.start);
        let mut queued = 0;
        if span > 0 && bytes > 0 {
            let at = start.max(range.start);
            for index in 0..count.min(LOOKAHEAD).min(span as usize) {
                let tick = u64::from(at) + index as u64;
                if !looping && tick >= u64::from(range.end) {
                    break;
                }
                let tick =
                    u64::from(range.start) + (tick - u64::from(range.start)) % u64::from(span);
                self.request(Consumer::Playback(index as u8), tick as f64, inputs.clone())?;
                queued += 1;
            }
        }
        // Only slots still asked for: cancelling the others again on every turn rewrote the queue under its lock each
        // turn, and the paint worker, which only tries that lock, lost turns to it (playback while panning dropped 5 of
        // 63 frames whenever fewer than all 48 slots were in use).
        for slot in (1 + queued)..=LOOKAHEAD {
            if self.wanted[slot].is_some() {
                self.cancel_slot(slot);
            }
        }
        self.flush();
        Ok(queued)
    }

    /// No wait, evaluation, accounting walk, frame clone or last-owner drop.
    /// `draw` must submit/borrow only; GPU readback and preparation are not allowed.
    pub fn with_ready(&self, consumer: Consumer, draw: impl FnOnce(Ready<'_>)) -> Status {
        if self.shared.closed.load(Ordering::Acquire) {
            return Status::Failed(Error::Closed);
        }
        let Some(slot) = consumer.slot() else {
            return Status::Failed(Error::InvalidRequest);
        };
        let Some(wanted) = &self.wanted[slot] else {
            return Status::Pending;
        };
        let Ok(mut state) = self.shared.state.try_lock() else {
            return Status::Busy;
        };
        let Outcome {
            stamp,
            status,
            ready,
        } = state.outcome[slot];
        if stamp != wanted.stamp || !self.shared.current(wanted) {
            return Status::Pending;
        }
        if status != Status::Ready {
            return status;
        }
        state.serial = state.serial.wrapping_add(1);
        let serial = state.serial;
        let Some(ticket) = ready else {
            return Status::Evicted;
        };
        let Some(entry) = state
            .cache
            .get_mut(ticket.index)
            .filter(|entry| entry.id == ticket.id)
        else {
            return Status::Evicted;
        };
        entry.used = serial;
        draw(Ready {
            key: &entry.key,
            list: &entry.frame.list,
            camera: entry.frame.camera,
            background: entry.frame.background,
            prepare_ms: entry.frame.ms,
            latency: entry.latency,
        });
        Status::Ready
    }

    pub fn stats(&self) -> Option<Stats> {
        let state = self.shared.state.try_lock().ok()?;
        Some(Stats {
            cached_frames: state.cache.len(),
            queued: state.demands.iter().flatten().filter(|d| d.queued).count()
                + self.dirty.iter().filter(|d| **d).count(),
            ..state.stats
        })
    }

    pub fn progress(&self) -> u64 {
        self.shared.progress.load(Ordering::Acquire)
    }

    pub fn close(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
        for slot in 0..SLOTS {
            self.cancel_slot(slot);
        }
        self.shared.changed.notify_all();
    }
}

#[derive(Clone)]
pub(crate) struct WorkerTicket {
    shared: Arc<Shared>,
    request: Request,
}

pub(crate) struct WorkerFrame {
    pub key: Key,
    pub frame: FrameData,
    pub generation: Arc<Generation>,
    pub pictures: Option<styk_engine::Engine>,
    /// From its request to its frame being complete on the scheduler (queue, snapshot and build).
    pub latency: Duration,
    /// The joint handles made with the frame, when its inputs asked for them.
    pub handles: Option<Arc<styk_eval::picking::Handles>>,
}

impl WorkerTicket {
    /// The next requested playback frame, in consumer order, on the paint worker.
    pub(crate) fn next_playback(&self) -> Option<Self> {
        if !self.current() { return None; }
        let request = {
            let state = self.shared.state.try_lock().ok()?;
            let demands = &state.demands[1..=LOOKAHEAD];
            let compatible = |request: &Request| request.key.document == self.request.key.document
                && request.key.revision == self.request.key.revision
                && request.key.resource_epoch == self.request.key.resource_epoch
                && self.shared.current(request);
            let after = demands.iter().position(|d| d.as_ref().is_some_and(|d|
                compatible(&d.request) && d.request.key.tick == self.request.key.tick)).map_or(0,|i|i+1);
            demands.iter().skip(after).flatten().find(|d| compatible(&d.request))?.request.clone()
        };
        // Dense input equality stays outside the queue lock and on this worker.
        if request.key.inputs != self.request.key.inputs || !self.current() { return None; }
        Some(Self { shared:self.shared.clone(), request })
    }
    pub fn current(&self) -> bool {
        self.shared.current(&self.request)
    }
    /// Whether a frame read for this ticket is still worth finishing: same revision, consumer not cancelled.
    pub fn alive(&self) -> bool {
        self.shared.alive(&self.request)
    }
    /// Why this ticket's own request failed, once it has. Never waits for the queue.
    pub fn failure(&self) -> Option<Error> {
        let state = self.shared.state.try_lock().ok()?;
        let outcome = state.outcome[self.request.slot];
        match outcome.status {
            Status::Failed(error) if outcome.stamp == self.request.stamp && self.current() => Some(error),
            _ => None,
        }
    }
    /// The serial of the request, in the order requests were made.
    pub fn stamp(&self) -> u64 {
        self.request.stamp
    }
    /// The newest completed stage frame of this ticket's revision, which may be older than this ticket's own demand:
    /// the stage shows it while the newer one is still being built. Never waits for the queue.
    pub fn newest_stage(&self) -> Option<Self> {
        let request = {
            let state = self.shared.state.try_lock().ok()?;
            let request = state.stage_ready.as_ref()?;
            if state.outcome[0].stamp != request.stamp || state.outcome[0].status != Status::Ready {
                return None;
            }
            request.clone()
        };
        (request.key.document == self.request.key.document && request.epoch == self.request.epoch && self.shared.current(&request))
            .then(|| Self { shared: self.shared.clone(), request })
    }
    pub fn key(&self) -> &Key {
        &self.request.key
    }
    pub fn identity(&self) -> (u64, u64, u64) {
        (
            self.request.key.document,
            self.request.epoch,
            self.request.stamp,
        )
    }

    /// Paint worker only. Clone the immutable list handle under a short lock,
    /// then ask the document source outside it. The sole paint worker holds its
    /// current frame and at most one cached playback successor for prefetch;
    /// each is admitted by the existing cache byte bound and dropped on the worker.
    pub fn read(&self) -> Result<Option<WorkerFrame>, Error> {
        #[cfg(feature = "devtools")]
        let _trace = styk_trace::span!("frame.prepare");
        if !self.current() {
            return Ok(None);
        }
        let (frame, source, latency, handles) = {
            let Ok(state) = self.shared.state.try_lock() else {
                return Ok(None);
            };
            let outcome = state.outcome[self.request.slot];
            if outcome.stamp != self.request.stamp {
                return Ok(None);
            }
            if let Status::Failed(error) = outcome.status {
                return Err(error);
            }
            if outcome.status != Status::Ready {
                return Ok(None);
            }
            let Some(ticket) = outcome.ready else {
                return Ok(None);
            };
            let Some(entry) = state
                .cache
                .get(ticket.index)
                .filter(|entry| entry.id == ticket.id)
            else {
                return Ok(None);
            };
            let frame = FrameData {
                generation: entry.frame.generation,
                tick: entry.frame.tick,
                list: entry.frame.list.clone(),
                camera: entry.frame.camera,
                background: entry.frame.background,
                ms: entry.frame.ms,
            };
            (frame, state.source.clone(), entry.latency, entry.handles.clone())
        };
        let pictures = source.as_ref().and_then(|source| source.picture_engine());
        let generation = source
            .and_then(|source| {
                source.snapshot(self.request.key.revision, self.request.key.resource_epoch)
            })
            .filter(|generation| generation.revision == self.request.key.revision)
            .ok_or(Error::RevisionUnavailable)?;
        if !self.current() {
            return Ok(None);
        }
        Ok(Some(WorkerFrame {
            key: self.request.key.clone(),
            frame,
            generation,
            pictures,
            latency,
            handles,
        }))
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        self.close();
    }
}

impl Shared {
    fn current(&self, request: &Request) -> bool {
        if request.slot == 0 {
            return self.alive(request) && request.stamp >= self.stage_floor.load(Ordering::Acquire);
        }
        !self.closed.load(Ordering::Acquire)
            && self.epoch.load(Ordering::Acquire) == request.epoch
            && self.tokens[request.slot].load(Ordering::Acquire) == request.stamp
    }

    /// Whether the request's revision is still the document's and its consumer was not cancelled: a frame read for it
    /// is still worth finishing, even if a newer one was asked for since.
    fn alive(&self, request: &Request) -> bool {
        !self.closed.load(Ordering::Acquire)
            && self.epoch.load(Ordering::Acquire) == request.epoch
            && self.tokens[request.slot].load(Ordering::Acquire) != 0
    }

    /// A stage frame was completed: older stage requests still being built are no longer worth finishing.
    fn supersede(&self, request: &Request) {
        if request.slot == 0 {
            self.stage_floor.fetch_max(request.stamp, Ordering::AcqRel);
        }
    }

    fn notify(&self) {
        self.progress.fetch_add(1, Ordering::Release);
        let listener = self.listener.lock().ok().and_then(|listener| listener.clone());
        if let Some(listener) = listener {
            listener();
        }
        (self.wake)();
    }

    fn run(&self) {
        let mut builder = FrameBuilder::default();
        let mut active = self.clock.now();
        loop {
            if self.step(&mut builder) {
                active = self.clock.now();
                builder.release_over(self.reuse_bytes);
                continue;
            }
            // Short sleeps between frames keep bounded object/encoder reuse.
            // A quiet document releases it after one second, on its worker.
            self.retire_idle(&mut builder, active);
            if self.closed.load(Ordering::Acquire) {
                self.clear();
                return;
            }
            let state = styk_doc::lock::spinning(&self.state);
            if state.demands.iter().flatten().any(|d| d.queued) {
                continue;
            }
            // Only workers wait. The timeout also closes the notify-before-wait
            // race for a lock-free close/revise; interface methods never wait.
            let waited = self.changed.wait_timeout(state, Duration::from_millis(25));
            drop(waited);
        }
    }

    fn retire_idle(&self, builder: &mut FrameBuilder, active: Duration) {
        if self.closed.load(Ordering::Acquire)
            || self.clock.now().saturating_sub(active) >= Duration::from_secs(1)
        {
            *builder = FrameBuilder::default();
        }
    }

    fn clear(&self) {
        let retired = {
            let mut state = styk_doc::lock::spinning(&self.state);
            state.demands.fill(None);
            state.stats.cached_bytes = 0;
            (std::mem::take(&mut state.cache), state.source.take())
        };
        drop(retired);
        self.notify();
    }

    /// One production worker unit, also driven by deterministic unit tests.
    fn step(&self, builder: &mut FrameBuilder) -> bool {
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        let (request, source, stale) = {
            let mut state = styk_doc::lock::spinning(&self.state);
            let stale = state.maintain(self);
            let request = state
                .next_demand(self.workers)
                .and_then(|slot| state.demands[slot].as_mut())
                .map(|demand| {
                    demand.queued = false;
                    demand.request.clone()
                });
            (request, state.source.clone(), stale)
        };
        drop(stale);
        let Some(request) = request else {
            return false;
        };
        if !self.current(&request) {
            return true;
        }
        {
            let mut state = styk_doc::lock::spinning(&self.state);
            if let Some(index) = state.find(&request) {
                if state.publishes(&request) {
                    state.publish_ready(&request, index);
                    self.supersede(&request);
                }
                state.stats.cache_hits += 1;
                drop(state);
                self.notify();
                return true;
            }
            // The same frame is being built for another consumer (the stage asks for a frame built ahead): this
            // demand waits for it, and `finish` answers it or queues it again.
            if state.building.iter().any(|other| other.fingerprint == request.fingerprint && keys_equal(&other.key, &request.key)) {
                return true;
            }
            if request.speculative() {
                state.speculating += 1;
            }
            state.building.push(request.clone());
            state.stats.inflight += 1;
        }
        let answer = source
            .and_then(|source| source.snapshot(request.key.revision, request.key.resource_epoch))
            .filter(|generation| generation.revision == request.key.revision)
            .ok_or(Error::RevisionUnavailable)
            .and_then(|generation| {
                self.playable.store(u64::from(generation.playable_ticks()), Ordering::Release);
                if request.key.tick >= f64::from(generation.playable_ticks()) {
                    return Err(Error::InvalidRequest);
                }
                #[cfg(feature = "devtools")]
                let _trace = styk_trace::span!("frame.build");
                let frame = builder.prepare(
                    &generation,
                    request.key.tick,
                    &request.key.inputs.scene,
                    || self.clock.now().as_secs_f64() * 1000.0,
                    || !self.current(&request),
                );
                let Some(frame) = frame else {
                    return Ok(None);
                };
                let handles = builder.take_handles();
                let handle_bytes = handles.as_ref().map_or(0, |h| h.handles.capacity() * std::mem::size_of::<styk_eval::picking::Handle>() + h.groups.capacity() * std::mem::size_of::<styk_eval::picking::Group>());
                let bytes = styk_eval::drawlist::retained_bytes_checked(&frame.list)
                    .map_err(|_| Error::Accounting)?
                    .checked_add(handle_bytes)
                    .ok_or(Error::Accounting)?
                    .checked_add(std::mem::size_of::<Entry>())
                    .and_then(|bytes| bytes.checked_add(request.key.inputs.retained_bytes()))
                    .ok_or(Error::Accounting)?;
                Ok(Some((frame, handles, bytes)))
            });
        self.finish(request, answer);
        true
    }

    fn finish(&self, request: Request, answer: Result<Option<(FrameData, Option<Arc<styk_eval::picking::Handles>>, usize)>, Error>) {
        let mut retired = Vec::new();
        let mut state = styk_doc::lock::spinning(&self.state);
        state.stats.inflight -= 1;
        state.unbuild(&request);
        let waiters = state.waiters(&request, self);
        if !self.current(&request) || !state.publishes(&request) {
            state.stats.discarded += 1;
            // The frame is not kept: what waited for it is built on its own.
            let requeued = state.requeue(&waiters);
            drop(state);
            drop(answer);
            if requeued {
                self.changed.notify_all();
            }
            self.notify();
            return;
        }
        // Another worker may have prepared the same key for another consumer.
        // Keep one payload/charge and retire the duplicate off the queue lock.
        retired.extend(state.maintain(self));
        if let Some(index) = state.find(&request) {
            state.publish_ready(&request, index);
            self.supersede(&request);
            state.answer(&waiters, index, self);
            state.stats.cache_hits += 1;
            drop(state);
            drop(retired);
            drop(answer);
            self.notify();
            return;
        }
        let status = match answer {
            Err(error) => Status::Failed(error),
            Ok(None) => Status::Pending,
            Ok(Some((frame, handles, bytes))) => {
                state.stats.prepared += 1;
                if request.priority == Priority::Playback {
                    let average = self.frame_bytes.load(Ordering::Relaxed);
                    self.frame_bytes.store(if average == 0 { bytes } else { (average * 7 + bytes) / 8 }, Ordering::Relaxed);
                }
                let limit = if request.priority == Priority::Playback {
                    self.lookahead_bytes
                        .load(Ordering::Acquire)
                        .min(self.cache_bytes)
                } else {
                    self.cache_bytes
                };
                while bytes <= limit
                    && (state.stats.cached_bytes > self.cache_bytes - bytes
                        || state.cache.len() >= SLOTS
                        || (request.priority == Priority::Playback
                            && state.playback_bytes() > limit - bytes))
                {
                    // Speculation competes in requested (nearest-first) order,
                    // including the incoming result, never by oldest use. When
                    // only its budget is full, removing another class cannot
                    // help: refuse the far result without disturbing that class.
                    let speculation_full = request.priority == Priority::Playback
                        && state.playback_bytes() > limit - bytes;
                    let effective_priority = |entry: &Entry| {
                        if entry.priority == Priority::Stage && !state.protected(entry, self) {
                            Priority::Thumbnail
                        } else {
                            entry.priority
                        }
                    };
                    let victim = state
                        .cache
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| {
                            let priority = effective_priority(e);
                            !state.protected(e, self)
                                && priority >= request.priority
                                && (!speculation_full || priority == Priority::Playback)
                                && (request.priority != Priority::Playback
                                    || priority != Priority::Playback
                                    || state.playback_rank(e, self) > request.slot - 1)
                        })
                        .max_by_key(|(_, e)| {
                            (
                                effective_priority(e),
                                if e.priority == Priority::Playback {
                                    state.playback_rank(e, self)
                                } else {
                                    0
                                },
                                std::cmp::Reverse(e.used),
                            )
                        })
                        .map(|(i, _)| i);
                    let Some(victim) = victim else {
                        break;
                    };
                    retired.push(state.remove(victim));
                }
                if bytes > limit
                    || state.stats.cached_bytes > self.cache_bytes.saturating_sub(bytes)
                    || state.cache.len() >= SLOTS
                    || (request.priority == Priority::Playback
                        && state.playback_bytes() > limit.saturating_sub(bytes))
                {
                    retired.push(Entry {
                        key: request.key.clone(),
                        fingerprint: request.fingerprint,
                        handles,
                        id: request.stamp,
                        epoch: request.epoch,
                        frame,
                        bytes,
                        used: 0,
                        priority: request.priority,
                        latency: Duration::ZERO,
                    });
                    Status::Failed(Error::Budget {
                        required: bytes,
                        limit,
                    })
                } else {
                    state.serial = state.serial.wrapping_add(1);
                    let used = state.serial;
                    state.stats.cached_bytes += bytes;
                    state.cache.push(Entry {
                        key: request.key.clone(),
                        fingerprint: request.fingerprint,
                        handles,
                        id: request.stamp,
                        epoch: request.epoch,
                        frame,
                        bytes,
                        used,
                        priority: request.priority,
                        latency: self.clock.now().saturating_sub(request.submitted),
                    });
                    let index = state.cache.len() - 1;
                    state.publish_ready(&request, index);
                    self.supersede(&request);
                    state.answer(&waiters, index, self);
                    Status::Ready
                }
            }
        };
        // A stage build given up on keeps the stage frame completed before it on show.
        if status != Status::Ready && !(request.slot == 0 && status == Status::Pending) {
            state.outcome[request.slot] = Outcome {
                stamp: request.stamp,
                status,
                ready: None,
            };
        }
        let requeued = status != Status::Ready && state.requeue(&waiters);
        drop(state);
        drop(retired);
        if requeued {
            self.changed.notify_all();
        }
        self.notify();
    }
}

#[cfg(test)]
impl Frames {
    /// Run the production preparation steps without a concurrent scheduler in
    /// worker-lifetime tests; the actual Painter still runs on its own worker.
    pub(crate) fn prepare_pending_for_test(&self) {
        let mut builder = FrameBuilder::default();
        for _ in 0..SLOTS * 2 {
            if !self.shared.step(&mut builder) { return; }
        }
        panic!("bounded frame preparations did not drain");
    }
}

#[cfg(test)]
mod tests;
