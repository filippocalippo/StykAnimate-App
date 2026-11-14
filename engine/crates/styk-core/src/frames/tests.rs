use super::*;
use styk_engine::{Budgets, Engine};
use styk_services::{FixedClock, Job, ManualSpawner};

#[path = "../../../styk-engine/tests/support/drawlist.rs"]
mod drawlist_payload;

struct Document {
    generation: Arc<Generation>,
    hook: Mutex<Option<Job>>,
    gone: Arc<AtomicBool>,
}
impl FrameDocument for Document {
    fn snapshot(&self, revision: u64, _: u64) -> Option<Arc<Generation>> {
        let hook = self.hook.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        (self.generation.revision == revision).then(|| self.generation.clone())
    }
}
impl Drop for Document {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::SeqCst);
    }
}

fn engine(name: &str) -> Engine {
    let engine = Engine::new(|| 0.0, Budgets::for_device(None));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../styk-eval/tests/fixtures")
        .join(name);
    engine
        .open(&std::fs::read(path).unwrap(), "json", "scheduler fixture")
        .unwrap();
    engine
}

fn document() -> Arc<Document> {
    Arc::new(Document {
        generation: engine("eval/color-transitions.json").generation().unwrap(),
        hook: Mutex::new(None),
        gone: Arc::new(AtomicBool::new(false)),
    })
}

fn frames(source: Arc<dyn FrameDocument>, config: Config) -> (Frames, ManualSpawner) {
    let spawner = ManualSpawner::new();
    let frames = Frames::new(
        7,
        0,
        0,
        &source,
        config,
        &spawner,
        Arc::new(FixedClock::new()),
        Arc::new(|| {}),
    )
    .unwrap();
    (frames, spawner)
}

fn drain(frames: &Frames) {
    let mut builder = FrameBuilder::default();
    for _ in 0..SLOTS * 2 {
        if !frames.shared.step(&mut builder) {
            return;
        }
    }
    panic!("worker failed to drain bounded requests");
}

#[test]
fn painter_prefetch_follows_playback_order_and_rejects_retired_requests() {
    for ticks in [[0.,1.,2.],[2.,1.,0.],[2.,0.,1.]] {
        let (mut frames,jobs) = frames(document(),Config::default());
        let inputs = Arc::new(Inputs::default());
        frames.request(Consumer::Stage,ticks[0],inputs.clone()).unwrap();
        for (i,tick) in ticks.into_iter().enumerate() {
            frames.request(Consumer::Playback(i as u8),tick,inputs.clone()).unwrap();
        }
        drain(&frames);
        let current = frames.stage_ticket().unwrap();
        let next = current.next_playback().expect("next frame in requested playback order");
        assert_eq!(next.read().unwrap().unwrap().key.tick,ticks[1]);
        frames.cancel(Consumer::Playback(1)).unwrap();
        assert!(!next.current());
        frames.revise(1,0).unwrap();
        assert!(current.next_playback().is_none());
        drop(frames); while jobs.run_next() {}
    }
}

#[test]
fn navigation_reuses_the_prepared_list_without_preparation_or_an_upload_identity_change() {
    let (frames, jobs) = frames(document(), Config::default());
    let mut host = crate::stage::Host::new(frames, [960, 540], Default::default()).unwrap();
    host.request(0., 1., 4, Options::default()).unwrap();
    drain(host.frames());
    let first = host
        .frames()
        .stage_ticket()
        .unwrap()
        .read()
        .unwrap()
        .unwrap()
        .frame
        .list;
    for i in 1..=10 {
        host.pan_by([i as f64, 0.]).unwrap();
        host.zoom_by(1.1, None).unwrap();
        host.request(0., 1., 4, Options::default()).unwrap();
        drain(host.frames());
        let next = host
            .frames()
            .stage_ticket()
            .unwrap()
            .read()
            .unwrap()
            .unwrap()
            .frame
            .list;
        assert!(
            Arc::ptr_eq(&first, &next),
            "navigation must preserve the upload identity"
        );
    }
    assert_eq!(host.frames().stats().unwrap().prepared, 1);
    drop(host);
    while jobs.run_next() {}
}

#[test]
fn in_flight_navigation_keeps_preparation_and_worker_reuse_survives_short_sleeps() {
    let clock = Arc::new(FixedClock::new());
    let source: Arc<dyn FrameDocument> = document();
    let jobs = ManualSpawner::new();
    let frames = Frames::new(
        9,
        0,
        0,
        &source,
        Config::default(),
        &jobs,
        clock.clone(),
        Arc::new(|| {}),
    )
    .unwrap();
    let mut host = crate::stage::Host::new(frames, [960, 540], Default::default()).unwrap();
    host.request(0., 1., 4, Options::default()).unwrap();
    let ticket = host.frames().stage_ticket().unwrap();
    host.pan_by([20., 0.]).unwrap();
    host.zoom_by(1.2, None).unwrap();
    host.request(0., 1., 4, Options::default()).unwrap();
    assert!(
        ticket.current(),
        "view changes cannot cancel world-space preparation"
    );
    assert_eq!(
        ticket.identity(),
        host.frames().stage_ticket().unwrap().identity()
    );
    let mut builder = FrameBuilder::default();
    assert!(host.frames().shared.step(&mut builder));
    let retained = builder.retained_bytes();
    assert!(retained > FrameBuilder::default().retained_bytes());
    clock.advance(Duration::from_millis(25));
    host.frames()
        .shared
        .retire_idle(&mut builder, Duration::ZERO);
    assert_eq!(builder.retained_bytes(), retained);
    builder.release_over(retained);
    assert_eq!(builder.retained_bytes(), retained);
    builder.release_over(retained - 1);
    assert_eq!(
        builder.retained_bytes(),
        FrameBuilder::default().retained_bytes()
    );
    host.request(0.5, 1., 4, Options::default()).unwrap();
    host.frames().shared.step(&mut builder);
    clock.advance(Duration::from_secs(1));
    host.frames()
        .shared
        .retire_idle(&mut builder, Duration::ZERO);
    assert_eq!(
        builder.retained_bytes(),
        FrameBuilder::default().retained_bytes()
    );
    host.request(1., 1., 4, Options::default()).unwrap();
    host.frames().shared.step(&mut builder);
    host.close();
    host.frames().shared.retire_idle(&mut builder, clock.now());
    assert_eq!(
        builder.retained_bytes(),
        FrameBuilder::default().retained_bytes()
    );
    while jobs.run_next() {}
}

fn status(frames: &Frames, consumer: Consumer) -> Status {
    frames.with_ready(consumer, |_| {})
}

#[test]
fn scheduler_lists_equal_engine_for_repository_fixtures() {
    for name in [
        "eval/color-transitions.json",
        "eval/movieclip-joined.json",
        "eval/parallax-layers.json",
        "eval/follow-figures.json",
    ] {
        let engine = engine(name);
        let source = Arc::new(Document {
            generation: engine.generation().unwrap(),
            hook: Mutex::new(None),
            gone: Arc::new(AtomicBool::new(false)),
        });
        let (mut frames, spawner) = frames(source, Config::default());
        for tick in [0.0, 0.5, 1.0] {
            let expected = engine.frame_now_at(tick).unwrap();
            frames
                .request(Consumer::Stage, tick, Arc::new(Inputs::default()))
                .unwrap();
            drain(&frames);
            assert_eq!(
                frames.with_ready(Consumer::Stage, |ready| {
                    drawlist_payload::assert_lists(ready.list, &expected.list);
                    assert_eq!(ready.camera, expected.camera);
                    assert_eq!(ready.background, expected.background);
                    assert_eq!(ready.key.tick, tick);
                }),
                Status::Ready
            );
        }
        drop(frames);
        while spawner.run_next() {}
    }
}

#[test]
fn one_thousand_views_while_a_worker_is_stalled_finish_the_first_and_deliver_the_last() {
    let source = document();
    let (frames, spawner) = frames(source.clone(), Config::default());
    let owner = Arc::new(Mutex::new(frames));
    let view = Arc::new(Inputs::default());
    owner
        .lock()
        .unwrap()
        .request(Consumer::Stage, 0.0, view.clone())
        .unwrap();
    let caller = owner.clone();
    *source.hook.lock().unwrap() = Some(Box::new(move || {
        // This callback runs inside the production snapshot/prepare path, with
        // the first request already in flight and no queue lock held.
        let mut frames = caller.lock().unwrap();
        for x in 1..=1000 {
            let mut view = Inputs::default();
            view.scene.translations = vec![(u32::MAX, [x as f64, 0.])];
            frames
                .request(Consumer::Stage, 0.0, Arc::new(view))
                .unwrap();
            let stats = frames.stats().unwrap();
            assert!(
                stats.queued <= 1
                    && stats.inflight <= 1
                    && stats.cached_bytes <= Config::default().cache_bytes
            );
        }
        assert_eq!(status(&frames, Consumer::Stage), Status::Pending);
    }));
    let shared = owner.lock().unwrap().shared.clone();
    assert!(shared.step(&mut FrameBuilder::default()));
    let frames = owner.lock().unwrap();
    // The frame that was being built is finished and kept for the stage to show on the way; the 998 views between
    // it and the last were never started.
    assert_eq!(frames.stats().unwrap().discarded, 0);
    drain(&frames);
    assert_eq!(
        frames.with_ready(Consumer::Stage, |ready| assert_eq!(
            ready.key.inputs.scene.translations[0].1[0],
            1000.0
        )),
        Status::Ready
    );
    assert_eq!(frames.stats().unwrap().prepared, 2);
    drop(frames);
    drop(owner);
    while spawner.run_next() {}
}

#[test]
fn revision_change_in_flight_rejects_old_result_and_retires_idle_cache() {
    let source = document();
    let (mut frames, spawner) = frames(source.clone(), Config::default());
    frames
        .request(Consumer::Stage, 0.0, Arc::new(Inputs::default()))
        .unwrap();
    drain(&frames);
    assert!(frames.stats().unwrap().cached_bytes > 0);
    frames.revise(1, 0).unwrap();
    drain(&frames);
    assert_eq!(
        frames.stats().unwrap().cached_bytes,
        0,
        "revision change with no new request frees the old cache"
    );
    frames.revise(0, 0).unwrap();
    frames
        .request(Consumer::Stage, 0.5, Arc::new(Inputs::default()))
        .unwrap();
    let owner = Arc::new(Mutex::new(frames));
    let caller = owner.clone();
    *source.hook.lock().unwrap() = Some(Box::new(move || {
        caller.lock().unwrap().revise(2, 0).unwrap()
    }));
    let shared = owner.lock().unwrap().shared.clone();
    assert!(shared.step(&mut FrameBuilder::default()));
    assert_eq!(owner.lock().unwrap().stats().unwrap().discarded, 1);
    assert_eq!(
        status(&owner.lock().unwrap(), Consumer::Stage),
        Status::Pending
    );
    drop(owner);
    while spawner.run_next() {}
}

#[test]
fn an_empty_outbox_does_not_schedule_a_retry_while_the_worker_holds_the_queue() {
    let spawner = ManualSpawner::new();
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    let source: Arc<dyn FrameDocument> = document();
    let mut frames = Frames::new(7, 0, 0, &source, Config::default(), &spawner,
        Arc::new(FixedClock::new()), Arc::new(move || { count.fetch_add(1, Ordering::SeqCst); })).unwrap();
    frames.request(Consumer::Stage, 0.0, Arc::new(Inputs::default())).unwrap();
    let shared = frames.shared.clone();
    let held = shared.state.lock().unwrap();
    let flushed = frames.flush();
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "idle must not schedule a contention retry");
    assert!(flushed, "an empty outbox has nothing to admit");
    drop(held);
    drain(&frames);
    assert_eq!(status(&frames, Consumer::Stage), Status::Ready);
    assert!(wakes.load(Ordering::SeqCst) > 0, "the worker's answer must still wake the interface");
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn contended_queue_admission_and_readiness_never_wait_and_keep_latest_stage() {
    let (mut frames, spawner) = frames(document(), Config::default());
    let shared = frames.shared.clone();
    let held = shared.state.lock().unwrap();
    for tick in [0.0, 0.5, 1.0] {
        frames
            .request(Consumer::Stage, tick, Arc::new(Inputs::default()))
            .unwrap();
    }
    assert_eq!(status(&frames, Consumer::Stage), Status::Busy);
    assert!(!frames.flush());
    assert!(frames.stats().is_none());
    frames.revise(0, 1).unwrap();
    frames
        .request(Consumer::Stage, 1.0, Arc::new(Inputs::default()))
        .unwrap();
    drop(held);
    assert!(frames.flush());
    drain(&frames);
    assert_eq!(
        frames.with_ready(Consumer::Stage, |ready| {
            assert_eq!(ready.key.tick, 1.0);
            assert_eq!(ready.key.resource_epoch, 1);
        }),
        Status::Ready
    );
    assert_eq!(frames.stats().unwrap().prepared, 1);
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn close_while_preparing_cancels_and_releases_document_and_cache() {
    let source = document();
    let gone = source.gone.clone();
    let weak_generation = Arc::downgrade(&source.generation);
    let (mut frames, spawner) = frames(source.clone(), Config::default());
    frames
        .request(Consumer::Stage, 0.0, Arc::new(Inputs::default()))
        .unwrap();
    drain(&frames);
    frames
        .request(Consumer::Stage, 0.5, Arc::new(Inputs::default()))
        .unwrap();
    let owner = Arc::new(Mutex::new(frames));
    let caller = owner.clone();
    *source.hook.lock().unwrap() = Some(Box::new(move || caller.lock().unwrap().close()));
    drop(source);
    let shared = owner.lock().unwrap().shared.clone();
    assert!(shared.step(&mut FrameBuilder::default()));
    while spawner.run_next() {}
    assert!(gone.load(Ordering::SeqCst));
    assert!(weak_generation.upgrade().is_none());
    assert_eq!(owner.lock().unwrap().stats().unwrap().cached_bytes, 0);
    assert_eq!(
        status(&owner.lock().unwrap(), Consumer::Stage),
        Status::Failed(Error::Closed)
    );
}

#[test]
fn priority_is_stage_then_playback_onion_preview_thumbnail() {
    let (mut frames, spawner) = frames(document(), Config::default());
    for consumer in [
        Consumer::Thumbnail(0),
        Consumer::Preview(0),
        Consumer::Onion(0),
        Consumer::Playback(0),
        Consumer::Stage,
    ] {
        frames
            .request(consumer, 0.0, Arc::new(Inputs::default()))
            .unwrap();
    }
    let mut builder = FrameBuilder::default();
    for consumer in [
        Consumer::Stage,
        Consumer::Playback(0),
        Consumer::Onion(0),
        Consumer::Preview(0),
        Consumer::Thumbnail(0),
    ] {
        assert_eq!(status(&frames, consumer), Status::Pending);
        assert!(frames.shared.step(&mut builder));
        assert_eq!(status(&frames, consumer), Status::Ready);
    }
    assert_eq!(frames.stats().unwrap().prepared, 1);
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn an_oversized_frame_is_refused_even_when_cache_is_empty() {
    let (mut frames, spawner) = frames(
        document(),
        Config {
            cache_bytes: 1,
            ..Default::default()
        },
    );
    frames
        .request(Consumer::Stage, 0.0, Arc::new(Inputs::default()))
        .unwrap();
    drain(&frames);
    assert!(matches!(
        status(&frames, Consumer::Stage),
        Status::Failed(Error::Budget { limit: 1, .. })
    ));
    assert_eq!(frames.stats().unwrap().cached_bytes, 0);
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn review_lookahead_keeps_the_two_nearest_requested_ticks() {
    let source = document();
    let view = Arc::new(Inputs::default());
    let (mut sizing, jobs) = frames(source.clone(), Config::default());
    sizing.request(Consumer::Stage, 0.0, view.clone()).unwrap();
    drain(&sizing);
    let charge = sizing.stats().unwrap().cached_bytes;
    drop(sizing);
    while jobs.run_next() {}
    let (mut frames, jobs) = frames(
        source,
        Config {
            cache_bytes: 2 * charge,
            lookahead_bytes: 2 * charge,
            ..Config::default()
        },
    );
    frames
        .lookahead(0, 0..3, false, 3, 2 * charge, view)
        .unwrap();
    drain(&frames);
    assert_eq!(
        status(&frames, Consumer::Playback(0)),
        Status::Ready,
        "the next tick must not be evicted for farther speculation"
    );
    assert_eq!(status(&frames, Consumer::Playback(1)), Status::Ready);
    assert!(matches!(
        status(&frames, Consumer::Playback(2)),
        Status::Failed(Error::Budget { .. })
    ));
    drop(frames);
    while jobs.run_next() {}
}

#[test]
fn review_readiness_does_no_full_view_comparison_for_dense_same_tick_views() {
    let (mut frames, jobs) = frames(document(), Config::default());
    for index in 0..20 {
        let mut view = Inputs::default();
        view.scene.translations = vec![(u32::MAX, [0.0, 0.0]); 65_536];
        view.scene.translations.last_mut().unwrap().1[0] = f64::from(index);
        frames
            .request(Consumer::Stage, 0.0, Arc::new(view))
            .unwrap();
        drain(&frames);
    }
    assert_eq!(frames.stats().unwrap().cached_frames, 20);
    FULL_KEY_COMPARISONS.with(|count| count.set(0));
    assert_eq!(
        frames.with_ready(Consumer::Stage, |ready| {
            assert_eq!(
                ready.key.inputs.scene.translations.last().unwrap().1[0],
                19.0
            );
        }),
        Status::Ready
    );
    assert_eq!(
        FULL_KEY_COMPARISONS.with(|count| count.get()),
        0,
        "readiness must resolve a scalar ticket, not compare translation arrays"
    );
    drop(frames);
    while jobs.run_next() {}
}

#[test]
fn wrapped_lookahead_moves_forward_and_a_smaller_budget_keeps_the_nearest() {
    let source = document();
    let view = Arc::new(Inputs::default());
    let (mut sizing, jobs) = frames(source.clone(), Config::default());
    sizing.request(Consumer::Stage, 0.0, view.clone()).unwrap();
    drain(&sizing);
    let charge = sizing.stats().unwrap().cached_bytes;
    drop(sizing);
    while jobs.run_next() {}
    let (mut frames, jobs) = frames(
        source,
        Config {
            cache_bytes: 2 * charge,
            lookahead_bytes: 2 * charge,
            ..Config::default()
        },
    );
    for start in [2, 0, 1] {
        frames
            .lookahead(start, 0..3, true, 3, 2 * charge, view.clone())
            .unwrap();
        drain(&frames);
        for rank in 0..2 {
            assert_eq!(
                frames.with_ready(Consumer::Playback(rank), |ready| {
                    assert_eq!(ready.key.tick, f64::from((start + u32::from(rank)) % 3));
                }),
                Status::Ready
            );
        }
        // The third does not fit: refused by the budget, or, once a frame was measured, not asked for at all.
        assert!(matches!(
            status(&frames, Consumer::Playback(2)),
            Status::Failed(Error::Budget { .. }) | Status::Pending
        ));
        assert!(frames.wanted[Consumer::Playback(2).slot().unwrap()].is_none() || start == 2, "after the first round the lookahead asks for the two that fit");
    }
    frames.lookahead(1, 0..3, true, 3, charge, view).unwrap();
    drain(&frames);
    assert_eq!(
        frames.with_ready(Consumer::Playback(0), |ready| assert_eq!(
            ready.key.tick,
            1.0
        )),
        Status::Ready
    );
    assert_eq!(frames.stats().unwrap().cached_frames, 1);
    drop(frames);
    while jobs.run_next() {}
}

#[test]
fn ready_tickets_survive_compaction_and_reject_a_reused_cache_slot() {
    let source = document();
    let (mut sizing, jobs) = frames(source.clone(), Config::default());
    // Size the same preparation metadata as the entries below. Navigation was
    // inline in the old View; translations own an additional vector allocation.
    let mut inputs = Inputs::default();
    inputs.scene.translations = vec![(u32::MAX, [0.0, 0.0])];
    sizing
        .request(Consumer::Stage, 0.0, Arc::new(inputs))
        .unwrap();
    drain(&sizing);
    let charge = sizing.stats().unwrap().cached_bytes;
    drop(sizing);
    while jobs.run_next() {}
    let (mut frames, jobs) = frames(
        source,
        Config {
            cache_bytes: 2 * charge,
            ..Config::default()
        },
    );
    for index in 0..3 {
        let mut view = Inputs::default();
        view.scene.translations = vec![(u32::MAX, [f64::from(index), 0.])];
        frames
            .request(Consumer::Preview(index), 0.0, Arc::new(view))
            .unwrap();
        drain(&frames);
    }
    FULL_KEY_COMPARISONS.with(|count| count.set(0));
    assert_eq!(
        frames.with_ready(Consumer::Preview(0), |_| panic!(
            "retired ticket aliased another entry"
        )),
        Status::Evicted
    );
    for index in 1..3 {
        assert_eq!(
            frames.with_ready(Consumer::Preview(index), |ready| assert_eq!(
                ready.key.inputs.scene.translations[0].1[0],
                f64::from(index)
            )),
            Status::Ready
        );
    }
    assert_eq!(FULL_KEY_COMPARISONS.with(|count| count.get()), 0);
    let mut retry = Inputs::default();
    retry.scene.translations = vec![(u32::MAX,[0.,0.])];
    frames.request(Consumer::Preview(0),0.,Arc::new(retry)).unwrap();
    drain(&frames);
    assert_eq!(status(&frames,Consumer::Preview(0)),Status::Ready,"an evicted identity can be requested again");

    drop(frames);
    while jobs.run_next() {}
}

#[test]
fn a_key_hash_collision_is_resolved_on_the_worker() {
    let (mut frames, jobs) = frames(document(), Config::default());
    frames
        .request(Consumer::Stage, 0.0, Arc::new(Inputs::default()))
        .unwrap();
    drain(&frames);
    let mut view = Inputs::default();
    view.scene.translations = vec![(u32::MAX, [1., 0.])];
    let wanted = frames
        .request(Consumer::Stage, 0.0, Arc::new(view))
        .unwrap();
    // Force an adversarial equal hash without replacing the first entry's key.
    frames.shared.state.lock().unwrap().cache[0].fingerprint = wanted.fingerprint();
    FULL_KEY_COMPARISONS.with(|count| count.set(0));
    drain(&frames);
    assert!(FULL_KEY_COMPARISONS.with(|count| count.get()) > 0);
    assert_eq!(frames.stats().unwrap().prepared, 2);
    FULL_KEY_COMPARISONS.with(|count| count.set(0));
    assert_eq!(
        frames.with_ready(Consumer::Stage, |ready| assert_eq!(
            ready.key.inputs.scene.translations[0].1[0],
            1.0
        )),
        Status::Ready
    );
    assert_eq!(FULL_KEY_COMPARISONS.with(|count| count.get()), 0);
    drop(frames);
    while jobs.run_next() {}
}

#[test]
fn signed_zero_keys_share_a_fingerprint() {
    let (mut frames, jobs) = frames(document(), Config::default());
    let first = frames
        .request(Consumer::Stage, -0.0, Arc::new(Inputs::default()))
        .unwrap();
    let view = Inputs::default();
    let second = frames
        .request(Consumer::Stage, 0.0, Arc::new(view))
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(first.fingerprint(), second.fingerprint());
    drop(frames);
    while jobs.run_next() {}
}

#[test]
fn a_playback_cache_hit_promoted_to_stage_cannot_be_evicted_by_lookahead() {
    let source = document();
    let (mut frames, spawner) = frames(source.clone(), Config::default());
    let view = Arc::new(Inputs::default());
    frames
        .request(Consumer::Playback(0), 0.0, view.clone())
        .unwrap();
    drain(&frames);
    let charge = frames.stats().unwrap().cached_bytes;
    drop(frames);
    while spawner.run_next() {}
    let (mut frames, spawner) = self::frames(
        source,
        Config {
            cache_bytes: charge,
            lookahead_bytes: charge,
            ..Default::default()
        },
    );
    frames
        .request(Consumer::Playback(0), 0.0, view.clone())
        .unwrap();
    drain(&frames);
    frames.request(Consumer::Stage, 0.0, view.clone()).unwrap();
    drain(&frames);
    frames.request(Consumer::Playback(1), 0.5, view).unwrap();
    drain(&frames);
    assert_eq!(status(&frames, Consumer::Stage), Status::Ready);
    assert!(frames.stats().unwrap().cached_bytes <= charge);
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn lookahead_wraps_half_open_range_and_actual_bytes_are_bounded() {
    let (mut frames, spawner) = frames(document(), Config::default());
    let view = Arc::new(Inputs::default());
    assert_eq!(
        frames
            .lookahead(9, 2..10, true, 48, 4096, view.clone())
            .unwrap(),
        8
    );
    let ticks: Vec<_> = frames
        .wanted
        .iter()
        .skip(1)
        .take(8)
        .map(|r| r.as_ref().unwrap().key.tick)
        .collect();
    assert_eq!(ticks, [9., 2., 3., 4., 5., 6., 7., 8.]);
    drain(&frames);
    assert!(frames.stats().unwrap().cached_bytes <= 4096);
    assert_eq!(
        frames
            .lookahead(9, 2..10, false, 48, 4096, view.clone())
            .unwrap(),
        1
    );
    assert_eq!(frames.lookahead(2, 2..10, false, 48, 0, view).unwrap(), 0);
    drain(&frames);
    assert_eq!(
        frames.stats().unwrap().cached_bytes,
        0,
        "zero lookahead budget retires cached speculative frames"
    );
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn every_preparation_input_changes_the_key_and_invalid_requests_are_visible() {
    let (mut frames, jobs) = frames(document(), Config::default());
    let base = frames
        .request(Consumer::Stage, 0., Arc::new(Inputs::default()))
        .unwrap();
    let mut variants = vec![Inputs::default(); 7];
    variants[0].scene.camera = false;
    variants[1].scene.effects = false;
    variants[2].scene.clip_to_canvas = false;
    variants[3].scene.background = Some(0xff123456);
    variants[4].scene.hidden_uids.push(1);
    variants[5].scene.translations.push((1, [10., 20.]));
    variants[6].scene.onions.push(Onion {
        tick: 1.,
        opacity: 0.3,
        tint: Some([0, 128, 255]),
        on_top: true,
        hidden_uids: vec![1],
    });
    for inputs in variants {
        assert_ne!(
            base,
            frames
                .request(Consumer::Stage, 0., Arc::new(inputs))
                .unwrap()
        );
    }
    assert_ne!(
        base,
        frames
            .request(Consumer::Stage, 0.25, base.inputs.clone())
            .unwrap()
    );
    assert_eq!(
        frames.request(Consumer::Stage, f64::NAN, base.inputs.clone()),
        Err(Error::InvalidRequest)
    );
    assert_eq!(
        frames.request(Consumer::Thumbnail(255), 0., base.inputs),
        Err(Error::InvalidRequest)
    );
    drop(frames);
    while jobs.run_next() {}
}

#[test]
fn spawn_failure_is_reported_and_started_workers_reclaim() {
    struct FailSecond {
        manual: ManualSpawner,
        count: AtomicUsize,
    }
    impl Spawner for FailSecond {
        fn spawn(&self, name: &str, job: Job) -> Result<(), SpawnError> {
            if self.count.fetch_add(1, Ordering::SeqCst) == 1 {
                Err(SpawnError("injected failure".into()))
            } else {
                self.manual.spawn(name, job)
            }
        }
    }
    let source = document();
    let gone = source.gone.clone();
    let spawner = FailSecond {
        manual: ManualSpawner::new(),
        count: AtomicUsize::new(0),
    };
    let source: Arc<dyn FrameDocument> = source;
    assert!(
        Frames::new(
            1,
            0,
            0,
            &source,
            Config::default(),
            &spawner,
            Arc::new(FixedClock::new()),
            Arc::new(|| {})
        )
        .is_err()
    );
    drop(source);
    assert!(spawner.manual.run_next());
    assert!(gone.load(Ordering::SeqCst));
}

#[test]
fn latency_uses_the_injected_clock() {
    let spawner = ManualSpawner::new();
    let clock = Arc::new(FixedClock::new());
    let source = document();
    let work_clock = clock.clone();
    *source.hook.lock().unwrap() = Some(Box::new(move || {
        work_clock.advance(Duration::from_millis(7))
    }));
    let source: Arc<dyn FrameDocument> = source;
    let mut frames = Frames::new(
        1,
        0,
        0,
        &source,
        Config::default(),
        &spawner,
        clock.clone(),
        Arc::new(|| {}),
    )
    .unwrap();
    frames
        .request(Consumer::Stage, 0.0, Arc::new(Inputs::default()))
        .unwrap();
    clock.advance(Duration::from_millis(3));
    drain(&frames);
    assert_eq!(
        frames.with_ready(Consumer::Stage, |ready| assert_eq!(
            ready.latency,
            Duration::from_millis(10)
        )),
        Status::Ready
    );
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn decoded_resource_bounds_replace_every_retained_frame_of_the_old_epoch() {
    let mut value = styk_doc::json::parse(include_bytes!(
        "../../../styk-eval/tests/fixtures/drawlist/drawing-cel.json"
    ))
    .unwrap();
    let figure = &mut value
        .make_obj()
        .unwrap()
        .get_mut("figure_types")
        .unwrap()
        .make_arr()
        .unwrap()[0];
    figure
        .make_obj()
        .unwrap()
        .get_mut("_styk")
        .unwrap()
        .make_obj()
        .unwrap()
        .get_mut("drawing")
        .unwrap()
        .make_obj()
        .unwrap()
        .set("bounds", styk_doc::Value::Null);
    let object = &mut value
        .make_obj()
        .unwrap()
        .get_mut("keyframes")
        .unwrap()
        .make_arr()
        .unwrap()[0]
        .make_obj()
        .unwrap()
        .get_mut("objects")
        .unwrap()
        .make_arr()
        .unwrap()[0];
    object.make_obj().unwrap().set("_stykVfx", styk_doc::json::parse(br#"{"figure":[{"version":2,"id":"bounds","type":"outline","enabled":true,"params":{"width":2,"opacity":1,"mode":0}}]}"#).unwrap());
    let engine = Engine::new(|| 0.0, Budgets::for_device(None));
    engine
        .open(
            styk_doc::json::to_string(&value).as_bytes(),
            "json",
            "bounds",
        )
        .unwrap();
    let source = Arc::new(Document {
        generation: engine.generation().unwrap(),
        hook: Mutex::new(None),
        gone: Arc::new(AtomicBool::new(false)),
    });
    let (mut frames, spawner) = frames(source, Config::default());
    let mut builder = FrameBuilder::default();
    let view = Arc::new(Inputs::default());
    frames.request(Consumer::Stage, 0.0, view.clone()).unwrap();
    assert!(frames.shared.step(&mut builder));
    let mut before = Vec::new();
    assert_eq!(
        frames.with_ready(Consumer::Stage, |ready| before =
            drawlist_payload::payload(ready.list)),
        Status::Ready
    );
    while engine.step() {}
    let expected = engine.frame_now(0).unwrap();
    assert_ne!(
        before,
        drawlist_payload::payload(&expected.list),
        "the decoder must change the actual effect grid"
    );
    frames.revise(0, 1).unwrap();
    frames.request(Consumer::Stage, 0.0, view).unwrap();
    assert!(frames.shared.step(&mut builder));
    assert_eq!(
        frames.with_ready(Consumer::Stage, |ready| drawlist_payload::assert_lists(
            ready.list,
            &expected.list
        )),
        Status::Ready
    );
    drop(builder);
    drop(frames);
    while spawner.run_next() {}
}

#[test]
fn a_stage_frame_finished_before_an_older_one_makes_the_older_obsolete() {
    let source = document();
    let (frames, spawner) = frames(source.clone(), Config::default());
    let owner = Arc::new(Mutex::new(frames));
    owner.lock().unwrap().request(Consumer::Stage, 0.0, Arc::new(Inputs::default())).unwrap();
    let older = owner.lock().unwrap().stage_ticket().unwrap();
    let caller = owner.clone();
    *source.hook.lock().unwrap() = Some(Box::new(move || {
        // While the first frame is being built, a newer one is asked for and finished on another worker.
        let shared = {
            let mut frames = caller.lock().unwrap();
            frames.request(Consumer::Stage, 1.0, Arc::new(Inputs::default())).unwrap();
            frames.shared.clone()
        };
        assert!(shared.step(&mut FrameBuilder::default()));
    }));
    let shared = owner.lock().unwrap().shared.clone();
    assert!(shared.step(&mut FrameBuilder::default()));
    let frames = owner.lock().unwrap();
    assert!(!older.current(), "an older stage request is obsolete once a newer frame is complete");
    let newest = older.newest_stage().map(|ticket| ticket.key().tick);
    assert_eq!(newest, Some(1.0), "any ticket of the revision finds the newest finished frame");
    let wanted = frames.stage_ticket().unwrap();
    assert_eq!(wanted.newest_stage().map(|ticket| ticket.key().tick), Some(1.0));
    assert_eq!(frames.with_ready(Consumer::Stage, |ready| assert_eq!(ready.key.tick, 1.0)), Status::Ready);
    assert_eq!(frames.stats().unwrap().discarded, 1);
    drop(frames);
    drop(owner);
    while spawner.run_next() {}
}

#[test]
fn a_stage_frame_older_than_the_newest_demand_is_shown_on_the_way() {
    let source = document();
    let (frames, spawner) = frames(source.clone(), Config::default());
    let owner = Arc::new(Mutex::new(frames));
    owner.lock().unwrap().request(Consumer::Stage, 0.0, Arc::new(Inputs::default())).unwrap();
    let caller = owner.clone();
    *source.hook.lock().unwrap() = Some(Box::new(move || {
        caller.lock().unwrap().request(Consumer::Stage, 1.0, Arc::new(Inputs::default())).unwrap();
    }));
    let shared = owner.lock().unwrap().shared.clone();
    assert!(shared.step(&mut FrameBuilder::default()));
    let frames = owner.lock().unwrap();
    let wanted = frames.stage_ticket().unwrap();
    assert_eq!(wanted.key().tick, 1.0);
    // The first frame was finished although a newer one was asked for meanwhile: the stage shows it until then.
    assert_eq!(wanted.newest_stage().map(|ticket| ticket.key().tick), Some(0.0));
    assert_eq!(frames.with_ready(Consumer::Stage, |_| {}), Status::Pending);
    drain(&frames);
    assert_eq!(wanted.newest_stage().map(|ticket| ticket.key().tick), Some(1.0));
    assert_eq!(frames.stats().unwrap().prepared, 2);
    drop(frames);
    drop(owner);
    while spawner.run_next() {}
}

#[test]
fn a_stage_demand_waits_for_the_same_frame_being_built_ahead() {
    let source = document();
    let (frames, spawner) = frames(source.clone(), Config { workers: 2, ..Config::default() });
    let owner = Arc::new(Mutex::new(frames));
    owner.lock().unwrap().around(0.0, Arc::new(Inputs::default()), None).unwrap();
    let caller = owner.clone();
    *source.hook.lock().unwrap() = Some(Box::new(move || {
        // The frame after the playhead is being built ahead when the stage asks for it: no second build starts, and
        // no frame ahead takes the last free worker.
        let shared = {
            let mut frames = caller.lock().unwrap();
            frames.request(Consumer::Stage, 1.0, Arc::new(Inputs::default())).unwrap();
            frames.shared.clone()
        };
        assert!(shared.step(&mut FrameBuilder::default()), "the stage's demand is taken");
        assert!(!shared.step(&mut FrameBuilder::default()), "frames ahead leave a worker for the stage");
        assert_eq!(caller.lock().unwrap().stats().unwrap().inflight, 1);
    }));
    let shared = owner.lock().unwrap().shared.clone();
    assert!(shared.step(&mut FrameBuilder::default()));
    let frames = owner.lock().unwrap();
    assert_eq!(frames.with_ready(Consumer::Stage, |ready| assert_eq!(ready.key.tick, 1.0)), Status::Ready);
    assert_eq!(frames.stats().unwrap().prepared, 1, "one build answered both");
    drain(&frames);
    drop(frames);
    drop(owner);
    while spawner.run_next() {}
}

#[test]
fn frames_ahead_keep_their_slot_while_the_playhead_moves_by_one() {
    let source = document();
    let (mut frames, spawner) = frames(source, Config::default());
    frames.around(3.0, Arc::new(Inputs::default()), None).unwrap();
    let stamps: Vec<_> = (0..8u8).map(|slot| frames.wanted[Consumer::Nearby(slot).slot().unwrap()].as_ref().map(|r| (r.key.tick, r.stamp))).collect();
    frames.around(4.0, Arc::new(Inputs::default()), None).unwrap();
    for (slot, before) in stamps.iter().enumerate() {
        let after = frames.wanted[Consumer::Nearby(slot as u8).slot().unwrap()].as_ref().map(|r| (r.key.tick, r.stamp));
        // 4 ± k keeps every frame of 3 ± k except the one that left the window (1) and the playhead's own (4).
        if before.is_some_and(|(tick, _)| (3.0..=8.0).contains(&tick) && tick != 4.0) {
            assert_eq!(after, *before, "slot {slot} kept its frame");
        }
    }
    let ticks: Vec<_> = (0..8u8).filter_map(|slot| frames.wanted[Consumer::Nearby(slot).slot().unwrap()].as_ref().map(|r| r.key.tick)).collect();
    assert!(ticks.contains(&9.0) && ticks.contains(&2.0) && ticks.contains(&5.0));
    frames.close();
    while spawner.run_next() {}
}

#[test]
fn a_frame_asked_with_handles_carries_the_handles_of_that_frame() {
    let source = document();
    let (mut frames, spawner) = frames(source.clone(), Config::default());
    let mut inputs = Inputs::default();
    inputs.scene.handles = Some(styk_engine::frame_builder::HandleRequest { selected_joint: -1, show_unselected: true, ..Default::default() });
    frames.request(Consumer::Stage, 0.0, Arc::new(inputs.clone())).unwrap();
    drain(&frames);
    let read = frames.stage_ticket().unwrap().read().unwrap().unwrap();
    let handles = read.handles.expect("handles were asked for");
    assert!(!handles.handles.is_empty(), "the fixture's figures have joints");
    // Moved figures carry their handles with them.
    let uid = handles.handles[0].uid;
    let point = handles.handles[0].point;
    inputs.scene.translations = vec![(uid, [10.0, -4.0])];
    frames.request(Consumer::Stage, 0.0, Arc::new(inputs)).unwrap();
    drain(&frames);
    let moved = frames.stage_ticket().unwrap().read().unwrap().unwrap().handles.unwrap();
    assert_eq!(moved.handles[0].point, [point[0] + 10.0, point[1] - 4.0]);
    frames.request(Consumer::Stage, 0.0, Arc::new(Inputs::default())).unwrap();
    drain(&frames);
    assert!(frames.stage_ticket().unwrap().read().unwrap().unwrap().handles.is_none());
    frames.close();
    while spawner.run_next() {}
}

#[test]
fn build_shows_the_handles_of_the_figure_it_builds_only() {
    let source = document();
    let (mut frames, spawner) = frames(source.clone(), Config::default());
    let mut inputs = Inputs::default();
    inputs.scene.handles = Some(styk_engine::frame_builder::HandleRequest { selected_joint: -1, show_unselected: true, ..Default::default() });
    frames.request(Consumer::Stage, 0.0, Arc::new(inputs.clone())).unwrap();
    drain(&frames);
    let all = frames.stage_ticket().unwrap().read().unwrap().unwrap().handles.unwrap();
    let uid = all.handles[0].uid;
    assert!(all.handles.iter().any(|handle| handle.uid != uid), "the fixture has another figure to leave out");
    inputs.scene.handles = Some(styk_engine::frame_builder::HandleRequest { selected_uid: Some(uid), selected_joint: -1, builder: true, show_static: true, only_uid: Some(uid), ..Default::default() });
    frames.request(Consumer::Stage, 0.0, Arc::new(inputs)).unwrap();
    drain(&frames);
    let built = frames.stage_ticket().unwrap().read().unwrap().unwrap().handles.unwrap();
    assert!(!built.handles.is_empty());
    assert!(built.handles.iter().all(|handle| handle.uid == uid), "no other figure's handle shows in Build");
    frames.close();
    while spawner.run_next() {}
}

/// Playback frames built far ahead never take the whole pool: one worker stays free for the stage's own demand and the
/// next frames of playback, which are often already built and answered at once. Without it, three workers building
/// frames ahead made the frame playback shows next wait for one of them, and a 60 Hz display dropped frames.
#[test]
fn frames_built_ahead_leave_a_worker_for_the_stage_and_the_next_frames() {
    let source = document();
    let (mut frames, spawner) = frames(source, Config { workers: 3, ..Config::default() });
    frames.lookahead(0, 0..40, false, 20, Config::default().lookahead_bytes, Arc::new(Inputs::default())).unwrap();
    let next = Consumer::Playback(0).slot().unwrap();
    let far = Consumer::Playback(5).slot().unwrap();
    {
        let mut state = frames.shared.state.lock().unwrap();
        assert_eq!(state.next_demand(3), Some(next), "the next frame of playback goes first");
        // Two workers already build frames far ahead: the third takes no more of them.
        state.speculating = 2;
        assert_eq!(state.next_demand(3), Some(next), "the next frames are not speculative");
        for slot in [next, next + 1] {
            state.demands[slot].as_mut().unwrap().queued = false;
        }
        assert_eq!(state.next_demand(3), None, "frames far ahead wait for a worker that is not the last free one");
        assert!(state.demands[far].as_ref().is_some_and(|demand| demand.queued));
        state.speculating = 1;
        assert!(state.next_demand(3).is_some_and(|slot| slot > next + 1), "with two workers free, frames ahead are built");
        state.speculating = 0;
    }
    frames.request(Consumer::Stage, 3.0, Arc::new(Inputs::default())).unwrap();
    {
        let mut state = frames.shared.state.lock().unwrap();
        state.speculating = 2;
        assert_eq!(state.next_demand(3), Some(Consumer::Stage.slot().unwrap()), "the stage's demand is taken by the free worker");
        state.speculating = 0;
    }
    frames.close();
    while spawner.run_next() {}
}

/// The lookahead asks for no more frames than its budget holds at the size the document's frames are: a scene whose
/// frames are large gets a shorter lookahead instead of frames built, refused and built again on every turn.
#[test]
fn the_lookahead_asks_for_no_more_frames_than_its_budget_holds() {
    let source = document();
    let (mut frames, spawner) = frames(source, Config::default());
    let budget = 32 << 20;
    assert_eq!(frames.lookahead(0, 0..100, false, LOOKAHEAD, budget, Arc::new(Inputs::default())).unwrap(), LOOKAHEAD, "before a frame was measured, the whole lookahead");
    frames.shared.frame_bytes.store(4 << 20, Ordering::Relaxed);
    assert_eq!(frames.lookahead(0, 0..100, false, LOOKAHEAD, budget, Arc::new(Inputs::default())).unwrap(), 8, "frames of 4 MiB: the eight a 32 MiB budget holds");
    assert!(frames.wanted[Consumer::Playback(8).slot().unwrap()].is_none(), "the rest are cancelled");
    frames.shared.frame_bytes.store(64 << 20, Ordering::Relaxed);
    assert_eq!(frames.lookahead(0, 0..100, false, LOOKAHEAD, budget, Arc::new(Inputs::default())).unwrap(), 2, "never fewer than the next two");
    frames.close();
    while spawner.run_next() {}
}
