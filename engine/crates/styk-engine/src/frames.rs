//! Frame preparation and its cache.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use styk_eval::doc::Camera;
use styk_eval::drawlist::DrawList;

use crate::{Engine, Generation};

/// A prepared frame: everything the renderer needs for one tick.
pub struct FrameData {
    pub generation: u64,
    pub tick: f64,
    pub list: Arc<DrawList>,
    /// The scene's camera at this tick.
    pub camera: Option<Camera>,
    /// The scene's backgrounds at this tick: both ids and the mix between them (0 to 255).
    pub background: (u32, u32, f64),
    /// Time spent preparing it.
    pub ms: f32,
}

/// One coherent read of the existing prepared-frame owner. Its epoch also
/// identifies the hidden/effect settings and decoded resource bounds.
pub struct FrameSnapshot {
    pub generation: Arc<Generation>,
    pub frame: Arc<FrameData>,
    pub epoch: u64,
}

/// Preparation totals since the document opened.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub prepared: u64,
    pub total_ms: f64,
    pub worst_ms: f32,
    /// Frames prepared on the calling thread because no worker had them ready.
    pub inline: u64,
    pub cached: usize,
    pub cached_bytes: usize,
}

/// Figures the session hides: by identity, and by the layers the document hides.
pub(crate) fn hidden_slots(generation: &Generation, frame: &styk_eval::eval::Frame, hidden_uids: &[u32]) -> Vec<bool> {
    let layers = generation.prepared.doc.layers.as_ref().filter(|layers| !layers.hidden.is_empty());
    if hidden_uids.is_empty() && layers.is_none() {
        return Vec::new();
    }
    frame
        .objects
        .iter()
        .map(|object| hidden_uids.contains(&object.uid) || layers.is_some_and(|layers| layers.hidden.iter().any(|id| id == layers.layer_of(object.uid))))
        .collect()
}

/// A frame's draw list. `cull`: the frame is for the screen, where it is drawn clipped to the artboard, so what lies outside the artboard
/// is left out ([`styk_eval::drawlist::cull_outside`]); an export keeps the whole list (its bytes do not change).
pub(crate) fn produce(generation: &Generation, tick: f64, hidden_uids: &[u32], effects: bool, cull: bool, clock: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>) -> FrameData {
    produce_reusing(generation, tick, hidden_uids, effects, cull, clock, None)
}

/// [`produce`], the scene built in the buffers a worker's frame before this one left (`spares`), to which this frame's are given back.
pub(crate) fn produce_reusing(generation: &Generation, tick: f64, hidden_uids: &[u32], effects: bool, cull: bool, clock: std::sync::Arc<dyn Fn() -> f64 + Send + Sync>, spares: Option<&mut Spares>) -> FrameData {
    let options = crate::frame_builder::Options { hidden_uids: hidden_uids.to_vec(), effects, clip_to_canvas: cull, ..Default::default() };
    let Some(spares) = spares else { return crate::frame_builder::FrameBuilder::prepare_fresh(generation, tick, &options, clock, None) };
    let data = crate::frame_builder::FrameBuilder::prepare_fresh(generation, tick, &options, clock, Some(&mut spares.scene));
    spares.bound();
    data
}

/// What a worker's frames leave for its next one (the buffers of a scene, [`styk_eval::geometry::SceneSpares`]): the worker that makes
/// frame after frame of a dense scene builds each in the buffers of the one before instead of allocating and freeing them under the
/// lock every thread's allocator shares. Kept only from one frame to the next: a worker lets them go before any other kind of work, once
/// it has waited [`Spares::IDLE_WAITS`] times in a row with nothing to do, and when they would hold more than [`Spares::most_bytes`]
/// or bring what all the workers keep above [`Spares::most_held`]. They hold no part of a document, only memory.
#[derive(Default)]
pub(crate) struct Spares {
    scene: styk_eval::geometry::SceneSpares,
    idle: u32,
    /// What this worker's spares add to [`HELD`].
    counted: usize,
    /// What the buffers of the last frame made in them held, kept or let go ([`Spares::last_scene_bytes`]).
    last: usize,
}

/// What the spares of every worker hold together (`Spares::counted` of each).
static HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Spares {
    /// Waits for work (each at most 50 ms, `Shared::wait_for_work`, or until work is published) after which the spares are let go of.
    pub(crate) const IDLE_WAITS: u32 = 8;

    /// The most one worker keeps: a thirty-second of the memory the module may use (64 MiB of 2 GiB), a scene of about 250,000
    /// segments. A larger scene is built as before.
    pub(crate) fn most_bytes() -> usize {
        styk_alloc::ceiling() / 32
    }

    /// The most all the workers keep together: an eighth of the memory (256 MiB of 2 GiB), the spares of five workers making frames
    /// of 200,000 segments at once. A worker whose spares would go above it builds its next frame as before.
    pub(crate) fn most_held() -> usize {
        styk_alloc::ceiling() / 8
    }

    /// After a frame: what it left is kept if it is within the bounds.
    fn bound(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        self.idle = 0;
        let bytes = self.scene.bytes();
        self.last = bytes;
        // This worker's count becomes `bytes`; the total is read with the new count added and the old one still in, so that two
        // workers counting at once both see each other (both may let theirs go, never both stay above the bound).
        let total = HELD.fetch_add(bytes, SeqCst).saturating_add(bytes).saturating_sub(self.counted);
        HELD.fetch_sub(self.counted, SeqCst);
        self.counted = bytes;
        if bytes > Self::most_bytes() || total > Self::most_held() {
            self.release();
        }
    }

    /// What the scene of the last frame made in these buffers held at its fullest, whether they were kept or let go after it.
    pub(crate) fn last_scene_bytes(&self) -> usize {
        self.last
    }

    /// The worker waited for work and found none.
    pub(crate) fn idle(&mut self) {
        self.idle = self.idle.saturating_add(1);
        if self.idle >= Self::IDLE_WAITS {
            self.release();
        }
    }

    /// Lets the buffers go.
    pub(crate) fn release(&mut self) {
        if self.counted != 0 {
            HELD.fetch_sub(std::mem::take(&mut self.counted), std::sync::atomic::Ordering::SeqCst);
        }
        if !self.scene.is_empty() {
            self.scene = Default::default();
        }
    }

    /// The memory held.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.scene.bytes()
    }

    /// What every worker's spares hold together.
    #[cfg(test)]
    pub(crate) fn held() -> usize {
        HELD.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Drop for Spares {
    fn drop(&mut self) {
        self.release();
    }
}

/// The frames the workers are making now, whatever revision each is for, and what making one frame of the document holds at
/// once (its scene's buffers and its draw list, as the last frame made measured it). An engine's, across the cache's publications.
#[derive(Default)]
pub(crate) struct Making {
    count: std::sync::atomic::AtomicUsize,
    lineage: std::sync::atomic::AtomicU64,
    working: std::sync::atomic::AtomicUsize,
    /// A worker found no room for a frame since the last frame was done.
    refused: std::sync::atomic::AtomicBool,
}

impl Making {
    /// What the frames being made may hold together: an eighth of the memory the module may use (240 MiB of 2 GiB, four frames of
    /// 200,000 segments). One frame is always made.
    pub(crate) fn most_bytes() -> usize {
        styk_alloc::ceiling() / 8
    }

    /// Counts one more frame of `lineage` being made, if there is room for it: none is being made, or a frame of this document was
    /// made before (until then what one holds is not known, and frames are made one at a time) and they fit [`Making::most_bytes`].
    pub(crate) fn start(&self, lineage: u64) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        let known = self.lineage.load(SeqCst) == lineage;
        let each = self.working.load(SeqCst);
        let mut count = self.count.load(SeqCst);
        loop {
            if count != 0 && !(known && (count + 1).saturating_mul(each) <= Self::most_bytes()) {
                self.refused.store(true, SeqCst);
                return false;
            }
            match self.count.compare_exchange_weak(count, count + 1, SeqCst, SeqCst) {
                Ok(_) => return true,
                Err(now) => count = now,
            }
        }
    }

    /// A frame of `lineage` was made, holding `working` bytes at its fullest.
    pub(crate) fn done(&self, lineage: u64, working: usize) {
        use std::sync::atomic::Ordering::SeqCst;
        self.working.store(working, SeqCst);
        self.lineage.store(lineage, SeqCst);
        self.lost();
    }

    /// One frame fewer is being made: it was done, or the thread making it stopped (at most one frame a thread; a thread that was making
    /// none leaves the count one short, which lets one more frame start).
    pub(crate) fn lost(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        let mut count = self.count.load(SeqCst);
        while count != 0 {
            match self.count.compare_exchange_weak(count, count - 1, SeqCst, SeqCst) {
                Ok(_) => break,
                Err(now) => count = now,
            }
        }
    }

    /// Whether a worker found no room since this was last asked.
    pub(crate) fn take_refused(&self) -> bool {
        self.refused.swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// Frames being made now.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.count.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A finite, nonnegative sample in the existing frame cache. Integer and fractional
/// callers share these identities; positive and negative zero have one identity.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) struct Sample(u64);

impl Sample {
    fn new(time: f64) -> Option<Sample> {
        (time.is_finite() && time >= 0.0).then(|| Sample(if time == 0.0 { 0 } else { time.to_bits() }))
    }
    pub(crate) fn time(self) -> f64 { f64::from_bits(self.0) }
    fn ahead(self, playhead: Sample, total: u32) -> f64 {
        (self.time() - playhead.time().rem_euclid(total.max(1) as f64)).rem_euclid(total.max(1) as f64)
    }
}
impl From<u32> for Sample {
    fn from(tick: u32) -> Self { Sample((tick as f64).to_bits()) }
}

mod cache;
pub(crate) use cache::{Cache, Work};

/// Small prepared metadata copied without retaining a dense frame or generation.
#[derive(Clone, Copy, Debug)]
pub struct FrameMetadata {
    pub generation: u64, pub epoch: u64, pub tick: f64,
    pub camera: Option<Camera>, pub background: (u32, u32, f64),
}

/// One coherent scalar generation header. Busy is separate from no document.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GenerationHeader {
    pub generation: u64, pub lineage: u64, pub revision: u64, pub total_ticks: u32,
}

pub use cache::Admission as FrameAdmission;

impl Engine {
    /// Drops evictable playback frame caches immediately to reclaim WASM memory (e.g. before a save).
    pub fn shed_caches(&self) {
        let storage = {
            let mut state = self.inner.state.lock();
            state.frames.shed_storage()
        };
        cache::drain_storage(&storage);
    }

    pub fn request(&self, playhead: u32, ticks: &[u32]) {
        self.request_keys(Sample::from(playhead), ticks.iter().copied().map(Sample::from).collect(), false);
    }

    pub fn request_samples(&self, playhead: f64, ticks: &[f64]) {
        let Some(playhead) = Sample::new(playhead) else { return; };
        self.request_keys(playhead, ticks.iter().copied().filter_map(Sample::new).collect(), false);
    }

    /// Single UI admission; Busy has not replaced the previous request.
    pub fn try_request_samples(&self, playhead: f64, ticks: &[f64]) -> FrameAdmission {
        let Some(playhead) = Sample::new(playhead) else { return FrameAdmission::Unchanged; };
        self.request_keys(playhead, ticks.iter().copied().filter_map(Sample::new).collect(), true)
    }

    fn request_keys(&self, playhead: Sample, wanted: Vec<Sample>, nonblocking: bool) -> FrameAdmission {
        let old = {
            let mut state = if nonblocking {
                let Some(state) = self.inner.state.try_lock() else { return FrameAdmission::Busy; }; state
            } else { self.inner.state.lock() };
            if self.inner.stopping.load(std::sync::atomic::Ordering::SeqCst) { return FrameAdmission::Unchanged; }
            let total = state.current.as_ref().map_or(1, |generation| generation.playable_ticks());
            state.frames.request(playhead, total, wanted)
        };
        drop(old); // Request buffers, like frame storage, never drop under State.
        self.inner.state.notify_all();
        FrameAdmission::Applied
    }

    pub fn frame(&self, tick: u32) -> Option<Arc<FrameData>> { self.frame_at(tick as f64) }

    /// A single nonblocking cache read. Never evaluates or repairs a cold sample.
    pub fn frame_at(&self, tick: f64) -> Option<Arc<FrameData>> {
        self.read_prepared(tick, None, |_, frame, _| frame.clone())
    }

    pub fn prepared_frame(&self, time: f64, expected: Option<(u64, u64)>) -> Option<FrameSnapshot> {
        self.read_prepared(time, expected, |generation, frame, epoch| FrameSnapshot {
            generation: generation.clone(), frame: frame.clone(), epoch,
        })
    }

    pub fn frame_matches(&self, time: f64, generation: u64, epoch: u64) -> bool {
        self.read_prepared(time, Some((generation, epoch)), |_, _, _| ()).is_some()
    }

    pub fn frame_ready_at(&self, time: f64) -> bool { self.read_prepared(time, None, |_, _, _| ()).is_some() }

    pub fn frame_metadata(&self, time: f64) -> Option<FrameMetadata> {
        self.read_prepared(time, None, |generation, frame, epoch| FrameMetadata {
            generation: generation.id, epoch, tick: frame.tick, camera: frame.camera, background: frame.background,
        })
    }

    fn read_prepared<R>(&self, time: f64, expected: Option<(u64, u64)>, read: impl FnOnce(&Arc<Generation>, &Arc<FrameData>, u64) -> R) -> Option<R> {
        let tick = Sample::new(time)?;
        let state = self.inner.state.try_lock()?;
        let generation = state.current.as_ref()?;
        let cache = &state.frames;
        if cache.generation != generation.id || expected.is_some_and(|identity| identity != (generation.id, cache.epoch)) { return None; }
        let storage = match cache.storage.try_lock() {
            Ok(storage) => storage,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        if storage.generation != generation.id || storage.epoch != cache.epoch { return None; }
        let frame = &storage.entries.get(&tick)?.data;
        if frame.generation != generation.id { return None; }
        Some(read(generation, frame, cache.epoch))
    }

    pub fn frame_epoch_current(&self, generation: u64, epoch: u64) -> bool {
        self.inner.state.try_lock().is_some_and(|state| state.current.as_ref().is_some_and(|current| current.id == generation)
            && state.frames.generation == generation && state.frames.epoch == epoch)
    }

    pub fn try_generation_header(&self) -> Result<Option<GenerationHeader>, FrameAdmission> {
        let state = self.inner.state.try_lock().ok_or(FrameAdmission::Busy)?;
        Ok(state.current.as_ref().map(|generation| GenerationHeader {
            generation: generation.id, lineage: generation.lineage, revision: generation.revision, total_ticks: generation.playable_ticks(),
        }))
    }

    /// Try-only generation capture for a worker-bound request. Busy is cold.
    pub fn try_generation(&self) -> Option<Arc<Generation>> { self.inner.state.try_lock()?.current.clone() }

    /// Capture the generation and prepared epoch together even after same-epoch
    /// eviction. The monitor repairs missing samples on its own worker.
    pub fn generation_for_frame_epoch(&self, generation: u64, epoch: u64) -> Option<Arc<Generation>> {
        let state = self.inner.state.try_lock()?;
        let current = state.current.as_ref()?;
        (current.id == generation && state.frames.generation == generation && state.frames.epoch == epoch).then(|| current.clone())
    }

    pub fn frame_now(&self, tick: u32) -> Option<Arc<FrameData>> { self.frame_now_at(tick as f64) }
    pub fn frame_now_at(&self, time: f64) -> Option<Arc<FrameData>> { self.prepared_frame_now_at(time).map(|snapshot| snapshot.frame) }

    /// Worker/CLI preparation returns the actual result even if immediately evicted.
    pub fn prepared_frame_now_at(&self, time: f64) -> Option<FrameSnapshot> {
        let tick = Sample::new(time)?;
        if let Some(ready) = self.prepared_frame(time, None) { return Some(ready); }
        let work = { let state = self.inner.state.lock(); state.frames.work(state.current.clone()) };
        work.prepare_now(self, tick)
    }

    /// The noise materials of generated effects are all made: frames prepared while they were not drew soft stand-ins
    /// (`frame_builder`), so the prepared frames are made again, as when decoded pictures arrive. Once per process.
    pub(crate) fn materials_ready(&self) {
        self.inner.state.lock().frames.invalidate_resources();
        self.inner.state.notify_all();
    }

    pub fn set_hidden(&self, uids: &[u32]) {
        while self.hidden_admission(uids, false) == FrameAdmission::Busy { std::thread::yield_now(); }
    }

    pub fn try_set_hidden(&self, uids: &[u32]) -> FrameAdmission { self.hidden_admission(uids, true) }

    fn hidden_admission(&self, uids: &[u32], nonblocking: bool) -> FrameAdmission {
        let (before, epoch) = {
            let state = if nonblocking { let Some(state) = self.inner.state.try_lock() else { return FrameAdmission::Busy; }; state } else { self.inner.state.lock() };
            (state.frames.hidden.clone(), state.frames.epoch)
        };
        // Compare/copy outside State. The second guard verifies this actual head.
        let same = &*before == uids;
        let mut replacement = (!same).then(|| Arc::from(uids));
        let (old_hidden, old_request) = {
            let mut state = if nonblocking { let Some(state) = self.inner.state.try_lock() else { return FrameAdmission::Busy; }; state } else { self.inner.state.lock() };
            let cache = &mut state.frames;
            if cache.epoch != epoch || !Arc::ptr_eq(&cache.hidden, &before) { return FrameAdmission::Busy; }
            if same { return FrameAdmission::Unchanged; }
            let old_hidden = std::mem::replace(&mut cache.hidden, replacement.take().expect("changed hidden head"));
            let generation = cache.generation;
            (old_hidden, cache.reset(generation))
        };
        drop((old_hidden, old_request));
        self.inner.state.notify_all();
        FrameAdmission::Applied
    }

    pub fn set_effects(&self, on: bool) { self.effects_admission(on, false); }
    pub fn try_set_effects(&self, on: bool) -> FrameAdmission { self.effects_admission(on, true) }

    fn effects_admission(&self, on: bool, nonblocking: bool) -> FrameAdmission {
        let old_request = {
            let mut state = if nonblocking { let Some(state) = self.inner.state.try_lock() else { return FrameAdmission::Busy; }; state } else { self.inner.state.lock() };
            if state.frames.effects == on { return FrameAdmission::Unchanged; }
            state.frames.effects = on;
            let generation = state.frames.generation;
            state.frames.reset(generation)
        };
        drop(old_request);
        self.inner.state.notify_all();
        FrameAdmission::Applied
    }

    pub fn try_frame_stats(&self) -> Option<FrameStats> { Some(self.inner.state.try_lock()?.frames.summary) }
    pub fn frame_stats(&self) -> FrameStats { self.inner.state.lock().frames.summary }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::cache::Storage as Cache;

    fn frame(generation: u64, tick: u32) -> FrameData {
        FrameData { generation, tick: tick as f64, list: Arc::new(DrawList::default()), camera: None, background: (0, 0, 0.0), ms: 1.0 }
    }

    #[test]
    fn resource_changes_requeue_cached_inflight_and_requested_frames() {
        let mut cache = Cache::new(1024 * 1024);
        cache.reset(7);
        cache.total = 10;
        cache.playhead = 2.into();
        let epoch = cache.epoch;
        cache.finish(7, epoch, 2.into(), Some(frame(7, 2))).unwrap();
        cache.wanted = vec![3.into(), 4.into()];
        assert_eq!(cache.take_wanted(), Some(3.into()));
        cache.invalidate_resources();
        assert!(cache.entries.is_empty());
        assert_eq!(cache.bytes, 0);
        let mut rebuilt = Vec::new();
        while let Some(tick) = cache.take_wanted() { rebuilt.push(tick.time()); }
        rebuilt.sort_unstable_by(f64::total_cmp);
        assert_eq!(rebuilt, [2.0, 3.0, 4.0]);
    }

    #[test]
    fn an_old_worker_cannot_finish_or_remove_the_newer_worker_for_the_same_tick() {
        let mut cache = Cache::new(1024 * 1024);
        cache.reset(7);
        cache.wanted = vec![0.into()];
        let old = cache.epoch;
        assert_eq!(cache.take_wanted(), Some(0.into()));
        cache.invalidate_resources();
        let current = cache.epoch;
        assert_eq!(cache.take_wanted(), Some(0.into()));
        assert!(cache.finish(7, old, 0.into(), Some(frame(7, 0))).is_none());
        assert!(cache.inflight.contains(&0.into()), "the new job still owns its tick");
        assert!(cache.finish(7, current, 0.into(), Some(frame(7, 0))).is_some());
        cache.reset(8);
        assert!(cache.finish(7, current, 0.into(), Some(frame(7, 0))).is_none(), "replacement drops old work");
        assert!(cache.entries.is_empty());
    }

    fn sample_frame(generation: u64, tick: Sample) -> FrameData {
        FrameData { generation, tick: tick.time(), list: Arc::new(DrawList::default()), camera: None, background: (0, 0, 0.0), ms: 1.0 }
    }

    #[test]
    fn fractional_resource_invalidation_requeues_exact_samples_and_rejects_old_workers() {
        let mut cache = Cache::new(1024 * 1024);
        cache.reset(7);
        cache.total = 10;
        let half = Sample::new(3.5).unwrap();
        let other = Sample::new(4.25).unwrap();
        cache.playhead = half;
        let old_epoch = cache.epoch;
        cache.finish(7, old_epoch, half, Some(sample_frame(7, half))).unwrap();
        cache.wanted = vec![other];
        assert_eq!(cache.take_wanted(), Some(other));
        cache.invalidate_resources();
        assert_eq!(cache.take_wanted(), Some(half));
        assert_eq!(cache.take_wanted(), Some(other));
        assert!(cache.finish(7, old_epoch, other, Some(sample_frame(7, other))).is_none());
        assert!(cache.inflight.contains(&other), "old worker cannot release newer sample owner");
        assert!(cache.finish(7, cache.epoch, other, Some(sample_frame(7, other))).is_some());
        cache.reset(8);
        assert!(cache.finish(7, old_epoch, half, Some(sample_frame(7, half))).is_none());
    }

    #[test]
    fn fractional_eviction_preserves_exact_playhead_and_existing_byte_budget() {
        let mut cache = Cache::new(700);
        cache.reset(7);
        cache.total = 10;
        let playhead = Sample::new(3.5).unwrap();
        cache.playhead = playhead;
        let epoch = cache.epoch;
        for time in [3.5, 3.0, 4.25, 8.75, 0.5] {
            let sample = Sample::new(time).unwrap();
            cache.finish(7, epoch, sample, Some(sample_frame(7, sample))).unwrap();
        }
        assert!(cache.bytes <= cache.budget);
        assert!(cache.entries.len() < 5);
        assert!(cache.entries.contains_key(&playhead));
        assert_eq!(cache.entries[&playhead].data.tick, 3.5);
    }

    /// Frames being made hold their scenes until they are done: one more starts only while they fit an eighth of the memory, a
    /// document's first frame is made alone (what one holds is not known yet), and one frame is always made.
    #[test]
    fn frames_being_made_together_fit_the_memory_frames_may_take() {
        // A memory of 1,024 MiB: frames may take 120 MiB (an eighth of the 960 below the reserve).
        styk_alloc::with_limit(1 << 30, || {
            let making = Making::default();
            assert_eq!(Making::most_bytes(), 120 << 20);
            assert!(making.start(1), "one frame is always made");
            assert!(!making.start(1), "what a frame of this document holds is not known yet: one at a time");
            assert!(making.take_refused());
            making.done(1, 50 << 20);
            assert!(making.start(1) && making.start(1), "two frames of 50 MiB fit");
            assert!(!making.start(1), "a third does not");
            assert!(!making.start(2), "nor a frame of another document, whose frames are not measured");
            making.done(1, 50 << 20);
            making.done(1, 50 << 20);
            assert_eq!(making.count(), 0);
            assert!(making.start(2), "with nothing being made, any frame starts");
            making.done(2, 2 << 20);
            assert!((0..60).all(|_| making.start(2)), "small frames are made as many at once as there are workers");
            // A thread that stopped while it made a frame never says it was done: it is counted out when it is reported lost.
            for _ in 0..60 { making.lost(); }
            assert!(making.start(3) && !making.start(3), "the first frame of a new document is made alone, whatever was lost before");
        });
    }

    /// The cache does not make a frame it would drop as soon as it was made: with the budget full of frames nearer the playhead, a
    /// farther one waits; a nearer one, or one after the playhead moved past what is kept, is made.
    #[test]
    fn a_frame_the_full_cache_would_drop_at_once_is_not_made() {
        let making = Making::default();
        let mut cache = Cache::new(DrawList::default().bytes() * 3 + 3 * 256);
        cache.reset(7);
        cache.total = 20;
        cache.playhead = 0.into();
        let epoch = cache.epoch;
        for tick in [0u32, 1, 2] { cache.finish(7, epoch, tick.into(), Some(frame(7, tick))).unwrap(); }
        assert_eq!(cache.entries.len(), 3);
        cache.wanted = vec![5.into()];
        assert_eq!(cache.take_admitted(&making, 7), cache::Taken::Kept);
        assert_eq!(making.count(), 0, "a frame not made is not counted");
        // The playhead moves past the frames kept: they are the farthest now, and the next frame takes the place of one of them.
        cache.playhead = 4.into();
        assert_eq!(cache.take_admitted(&making, 7), cache::Taken::Tick(5.into()));
        assert_eq!(making.count(), 1);
    }

    /// A worker makes each frame in the buffers its frame before left (`Spares`): the frames are the ones made from nothing, of every
    /// fixture in turn (a document's first frame is made in another document's buffers), at keys and between them; the buffers are kept
    /// across a short wait and let go after `IDLE_WAITS` waits with nothing to do, or at once.
    #[test]
    fn frames_made_in_a_workers_spares_are_the_frames_made_fresh() {
        let clock: Arc<dyn Fn() -> f64 + Send + Sync> = Arc::new(|| 0.0);
        let mut spares = Spares::default();
        let mut lent = 0;
        for name in ["eval/follow-figures.json", "eval/sheet-mixed-keys.json", "eval/movieclip-joined.json", "eval/color-transitions.json", "vfx/attached.json", "drawlist/painted-limbs.json"] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures").join(name);
            let engine = Engine::new(|| 0.0, crate::Budgets::for_device(None));
            engine.open(&std::fs::read(path).unwrap(), "json", name).unwrap();
            let generation = engine.generation().unwrap();
            let total = generation.playable_ticks().max(1) as f64;
            for tick in [0.0, 1.0, 0.5, total - 1.0, (total / 2.0).floor() + 0.5, 0.0] {
                let tick = tick.clamp(0.0, total - 1.0);
                lent += usize::from(spares.bytes() > 0);
                let fresh = produce(&generation, tick, &[], true, true, clock.clone());
                let reused = produce_reusing(&generation, tick, &[], true, true, clock.clone(), Some(&mut spares));
                assert_eq!(format!("{:?}", reused.list), format!("{:?}", fresh.list), "{name}@{tick}");
                assert_eq!((reused.camera, reused.background), (fresh.camera, fresh.background), "{name}@{tick}");
            }
        }
        assert!(lent > 0, "frames were made in what the frame before left");
        assert!(spares.bytes() > 0);
        // What every worker keeps is counted together (other tests' workers may add theirs meanwhile, never take this one's away).
        assert!(Spares::held() >= spares.bytes(), "the spares are counted among what all the workers keep");
        for _ in 1..Spares::IDLE_WAITS { spares.idle(); }
        assert!(spares.bytes() > 0, "kept across a short wait");
        spares.idle();
        assert_eq!((spares.bytes(), spares.counted), (0, 0), "let go once the worker has had nothing to do for a while, and no longer counted");
    }
}

#[cfg(test)]
#[path = "frames/d7_tests.rs"]
mod d7_tests;

#[cfg(feature = "inspect")]
impl Cache { pub(crate) fn inspection_stats(&self)->FrameStats { self.summary } }
