//! The transport on the fake device: the clock across nonzero starts, seeks, loops, silence, stalls and underruns, endpoint
//! formats (44.1/48/96 kHz, multichannel, clocks counting in other units), stop priority, stale prepares, cancellation that
//! wakes a blocked decoder, reclamation off the output thread, scrub, device loss and memory under oversubscription.
//! The fake runs the real stream driver; only time and the device are the test's.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use styk_core::audio::wav::parse_wave;
use styk_core::audio::{Budget, AudioState, CACHE_BYTES, AudioTransport, Event, MediaClock, MixPlan, PlanClip, SourceBytes, Then, WavSource, WallClock};
use styk_services::audio::clock::Reading;
use styk_services::audio::fake::{FakeConfig, FakeOutput};
use styk_services::audio::{AudioDecoder, AudioError, HostClock};
use styk_services::Cancel;


#[path = "support/mod.rs"]
mod support;
use support::audio::*;

// ---- decoders that disagree on a recording's length ------------------------------------------------------------------

#[test]
fn a_decode_shorter_or_longer_than_the_stored_length_plays_the_clips_as_stored() {
    // How much longer (+) or shorter (-) this platform decodes the recording than its project stores, and whether the
    // person is told: up to 100 ms (a codec's priming and a frame of padding) silently, more with today's message.
    for (offset, told) in [(0.0, false), (-0.016, false), (-0.05, false), (0.05, false), (-1.0, true), (1.0, true)] {
        let store = styk_core::audio::SourceStore::new(Budget::new(BIG), TestDecoder::new(Behavior::Tone(offset)));
        let audio = state(&[("a", b"a compressed recording", 3.0)], &[("a", 0.5, 0.0, 3.0, 1.0)]);
        let plan = styk_core::audio::build_plan(&store, &audio, 0.0, 10.0, &Cancel::new()).unwrap_or_else(|error| panic!("{offset}: refused: {error}"));
        // The clip's stored placement is what plays: it ends where the project says, whatever the decode's length.
        assert_eq!(plan.end_sample(), 3 * 48_000 + 24_000, "{offset}");
        assert_eq!(plan.differing().len(), told as usize, "{offset}");
        if told {
            let differing = &plan.differing()[0];
            assert_eq!((&*differing.asset_id, differing.name.as_str(), differing.stored), ("a", "a.wav", 3.0));
            assert!((differing.decoded - (3.0 + offset)).abs() < 1e-3, "{offset}: {}", differing.decoded);
        }
        let block = |at: f64| {
            let mut out = vec![0.0f32; 2 * 480];
            plan.mix((at * 48_000.0).round() as u64, &mut out).unwrap();
            out.iter().any(|v| v.abs() > 0.01)
        };
        // The 10 ms before the clip's end: the recording where the decode reaches it, silence where it ran shorter.
        assert_eq!(block(3.485), offset > -0.015, "{offset}");
        // Inside, the recording plays; past the clip's end nothing does, however long the decode.
        assert!(block(1.0), "{offset}");
        assert!(!block(3.5), "{offset}");
    }
}

#[test]
fn a_project_measured_by_another_platform_s_decoder_plays_here_and_keeps_its_recording() {
    // Saved on the desktop, where FFmpeg measured the AAC recording at 2.016 s; a phone's decoder cuts the encoder's padding
    // and gets 2.000 s. The project plays to its stored end, and nothing decoded is written into it.
    let original: &[u8] = b"an AAC recording as the person imported it";
    let audio = state(&[("a", original, 2.016)], &[("a", 0.0, 0.0, 2.016, 1.0)]);
    let mut rig = rig_with(config(), TestDecoder::new(Behavior::Tone(-0.016)), BIG, true);
    rig.transport.play_range(&audio, 0.0, 2.016);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while !events.iter().any(|e| matches!(e, Event::Started { .. })) {
        let polled = rig.transport.poll();
        assert!(polled.iter().all(|e| !matches!(e, Event::Failed { .. })), "refused");
        events.extend(polled);
        assert!(Instant::now() < deadline, "the prepare did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(events.iter().all(|e| !matches!(e, Event::Differing { .. })), "16 ms is a decoder's padding: nobody is told");
    for _ in 0..250 {
        rig.step_ms(10);
    }
    assert_eq!(rig.running(), Some((2.016 * 48_000.0, true)), "the clock runs to the stored end and holds there");
    let asset = audio.asset("a").unwrap();
    assert_eq!((asset.original().as_deref(), asset.duration, asset.size), (Some(original), 2.016, original.len() as u64));
    // The same project where the decode is a second short (a recording this decoder cannot read fully): it plays, and the
    // transport says which recording it is, once per prepare.
    let mut rig = rig_with(config(), TestDecoder::new(Behavior::Tone(-1.0)), BIG, true);
    rig.transport.play_range(&audio, 0.0, 2.016);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while !events.iter().any(|e| matches!(e, Event::Started { .. })) {
        events.extend(rig.transport.poll());
        assert!(Instant::now() < deadline, "the prepare did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(5));
    events.extend(rig.transport.poll());
    let told: Vec<_> = events.iter().filter_map(|e| match e { Event::Differing { recordings, .. } => Some(recordings.clone()), _ => None }).collect();
    assert_eq!(told.len(), 1);
    assert_eq!((told[0][0].name.as_str(), told[0][0].stored), ("a.wav", 2.016));
    assert!(events.iter().all(|e| !matches!(e, Event::Failed { .. })));
}

// ---- the clock --------------------------------------------------------------------------------------------------------

#[test]
fn the_clock_runs_from_a_nonzero_start_after_the_start_latency() {
    let audio = state(&[("a", &tone(3.0), 3.0)], &[("a", 0.0, 0.0, 3.0, 1.0)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 1.0, 2.0);
    assert_eq!(rig.transport.reading(), Reading::Stopped, "nothing is playing until the plan is handed over");
    rig.until_started();
    assert_eq!(rig.transport.reading(), Reading::Pending, "the output has not applied the command yet");
    let t0 = rig.fake.host_ns();
    rig.step_ms(1);
    assert_eq!(rig.transport.reading(), Reading::Starting, "applied, but no frame has reached the endpoint (20 ms latency)");
    assert_eq!(rig.transport.media_time(), None);
    for after_ms in [60u64, 100, 250, 500] {
        let target = t0 + (20 + after_ms) * 1_000_000;
        rig.fake.advance(target - rig.fake.host_ns());
        let (sample, held) = rig.running().expect("running");
        let expected = 48_000.0 + after_ms as f64 * 48.0;
        assert!(!held && (sample - expected).abs() <= 2.0, "{after_ms} ms after the first frame: {sample} vs {expected}");
        assert!((rig.transport.media_time().unwrap() - expected / RATE).abs() < 1e-4);
    }
}

#[test]
fn the_first_block_the_device_gets_is_the_mix_at_the_start_sample() {
    let audio = state(&[("a", &tone(3.0), 3.0)], &[("a", 0.5, 0.25, 2.0, 0.8)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 1.25, 2.0);
    rig.until_started();
    rig.step_ms(1);
    let captured = rig.fake.take_captured();
    assert_eq!(captured.len(), 960 * 2, "the buffer was filled once before the device started");
    let mut expected = vec![0.0f32; 960 * 2];
    plan_of(&audio, 1.25, 2.0).mix(60_000, &mut expected).unwrap();
    assert!(same_bits(&captured, &expected), "the device got the mix at the start sample");
    assert!(captured.iter().any(|v| *v != 0.0));
}

#[test]
fn every_endpoint_format_and_clock_unit_gives_the_same_media_time() {
    // (endpoint rate, channels, clock frequency): a 44.1 kHz, a 96 kHz and a 5.1 endpoint, and clocks counting 10 MHz and 1 kHz.
    for (rate, channels, frequency) in [(44_100u32, 2u16, 44_100u64), (48_000, 2, 48_000), (96_000, 2, 96_000), (48_000, 6, 48_000), (44_100, 2, 10_000_000), (96_000, 8, 1_000)] {
        let audio = state(&[("a", &tone(2.0), 2.0)], &[("a", 0.0, 0.0, 2.0, 1.0)]);
        let mut rig = rig(FakeConfig { endpoint_rate: rate, endpoint_channels: channels, clock_frequency: frequency, ..config() });
        let info = rig.transport.output_info().unwrap().clone();
        assert_eq!((info.endpoint_rate, info.endpoint_channels), (rate, channels));
        rig.transport.play_range(&audio, 0.5, 1.5);
        rig.until_started();
        let t0 = rig.fake.host_ns();
        rig.fake.advance_ms(20 + 300);
        let (sample, held) = rig.running().unwrap_or_else(|| panic!("{rate}/{channels}/{frequency}: not running: {:?}", rig.transport.reading()));
        let expected = 24_000.0 + 300.0 * 48.0;
        assert!(!held && (sample - expected).abs() <= 3.0 + 48_000.0 / frequency as f64, "{rate} Hz {channels} ch clock {frequency}: {sample} vs {expected} (started at {t0})");
    }
}

#[test]
fn a_seek_or_loop_is_a_new_epoch_and_flushes_what_was_queued() {
    let audio = state(&[("a", &tone(4.0), 4.0)], &[("a", 0.0, 0.0, 4.0, 1.0)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 1.0, 3.0);
    rig.until_started();
    rig.fake.advance_ms(200);
    assert!(rig.fake.queued_frames() > 0);
    let resets = rig.fake.resets();
    // Loop: play again from the range start.
    rig.transport.play_range(&audio, 1.0, 3.0);
    rig.until_started();
    assert_eq!(rig.transport.reading(), Reading::Pending);
    rig.fake.take_captured();
    let restarted_at = rig.fake.host_ns();
    rig.step_ms(1);
    assert!(rig.fake.resets() > resets, "the stream was reset: what was queued is discarded now, not played out");
    assert_eq!(rig.transport.reading(), Reading::Starting);
    let first_block = rig.fake.take_captured();
    let mut expected = vec![0.0f32; 960 * 2];
    plan_of(&audio, 1.0, 3.0).mix(48_000, &mut expected).unwrap();
    assert!(same_bits(&first_block, &expected), "the new epoch starts at the range start, not where the old one was");
    let target = restarted_at + 20_000_000 + 100_000_000;
    rig.fake.advance(target - rig.fake.host_ns());
    let (sample, _) = rig.running().unwrap();
    assert!((sample - (48_000.0 + 4_800.0)).abs() <= 2.0, "{sample}");
}

#[test]
fn stop_discards_the_queue_at_once_and_the_stream_goes_idle() {
    let audio = state(&[("a", &tone(2.0), 2.0)], &[("a", 0.0, 0.0, 2.0, 1.0)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 0.0, 2.0);
    rig.until_started();
    rig.fake.advance_ms(100);
    assert!(rig.fake.is_running() && rig.fake.queued_frames() > 0);
    rig.transport.stop();
    assert_eq!(rig.transport.reading(), Reading::Stopped);
    let before = rig.fake.take_captured().len();
    rig.fake.advance_ms(1);
    assert!(!rig.fake.is_running(), "the stream was stopped");
    assert_eq!(rig.fake.queued_frames(), 0, "and reset: the 20 ms that were queued never play");
    rig.fake.advance_ms(200);
    assert_eq!(rig.fake.take_captured().len(), 0, "an idle stream renders nothing ({before} samples before)");
}

#[test]
fn the_range_end_holds_the_media_time_in_silence_until_stopped() {
    let audio = state(&[("a", &tone(2.0), 2.0)], &[("a", 0.0, 0.0, 2.0, 1.0)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 0.0, 0.1);
    rig.until_started();
    rig.fake.advance_ms(400);
    let (sample, held) = rig.running().unwrap();
    assert!(held && sample == 4_800.0, "{sample} {held}");
    assert!(rig.transport.has_ended());
    assert_eq!(rig.transport.media_time(), Some(0.1));
    rig.fake.advance_ms(2000);
    assert_eq!(rig.transport.media_time(), Some(0.1), "it holds");
    assert_eq!(rig.transport.underruns(), 0);
}

#[test]
fn a_late_callback_flushes_and_re_anchors_without_the_media_time_jumping_or_sound_being_skipped() {
    for advances in [true, false] {
        let audio = state(&[("a", &tone(4.0), 4.0)], &[("a", 0.0, 0.0, 4.0, 1.0)]);
        let mut rig = rig(FakeConfig { position_advances_in_underrun: advances, ..config() });
        rig.transport.play_range(&audio, 0.0, 4.0);
        rig.until_started();
        rig.fake.advance_ms(300);
        assert_eq!(rig.transport.underruns(), 0);
        // The output thread misses ten periods (100 ms): the 20 ms buffer runs dry.
        let before = rig.running().unwrap().0;
        rig.fake.skip_wakes(10);
        rig.fake.advance_ms(105);
        // The first wake after the stall sees the dry device; the stream is flushed and anchored afresh, and the clock reads again
        // once the first new frame is heard.
        rig.fake.advance_ms(90);
        assert!(rig.transport.underruns() >= 1, "advances={advances}: the dry device was seen");
        let (during, _) = rig.running().unwrap();
        // The media time moved only for what was heard: not by the 135 ms of wall time that passed.
        assert!(during - before < 48.0 * 120.0, "advances={advances}: {before} -> {during}");
        // And it carries on: no sound was skipped, so later audio is contiguous project samples.
        rig.fake.take_captured();
        rig.fake.advance_ms(500);
        let (after, held) = rig.running().unwrap();
        assert!(!held && after > during + 48.0 * 400.0, "advances={advances}: {during} -> {after}");
        let captured = rig.fake.take_captured();
        assert!(!captured.is_empty() && captured.iter().any(|v| *v != 0.0));
    }
}

#[test]
fn after_a_late_callback_the_sound_continues_where_the_renderer_was() {
    // Drive the clock cell directly through the transport on a fake whose position keeps counting through the dry stretch.
    let audio = state(&[("a", &tone(4.0), 4.0)], &[("a", 0.0, 0.0, 4.0, 1.0)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 0.0, 4.0);
    rig.until_started();
    rig.fake.advance_ms(200);
    rig.fake.take_captured();
    rig.fake.skip_wakes(12);
    rig.fake.advance_ms(200);
    rig.fake.advance_ms(30);
    let state = rig.transport.reading();
    assert!(matches!(state, Reading::Running { .. }));
    let captured = rig.fake.take_captured();
    // What was written after the gap starts at the project sample where the renderer stopped: contiguous with what came before.
    let plan = plan_of(&audio, 0.0, 4.0);
    let written_before = 48_000.0 * 0.2 + 960.0; // 200 ms heard plus the 20 ms buffer queued at that time
    let first = (written_before as u64 / 480) * 480;
    let mut window = vec![0.0f32; 480 * 2];
    plan.mix(first, &mut window).unwrap();
    let found = captured.windows(window.len()).step_by(2).any(|w| w.iter().zip(&window).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(found, "the renderer continued at a contiguous project sample");
}

// ---- the handoff -------------------------------------------------------------------------------------------------------

#[test]
fn a_stop_is_never_lost_behind_many_plays_that_the_output_thread_has_not_read() {
    let audio = state(&[("a", &tone(2.0), 2.0)], &[("a", 0.0, 0.0, 2.0, 1.0)]);
    let mut rig = rig(config());
    let plan = plan_of(&audio, 0.0, 2.0);
    rig.fake.skip_wakes(1_000_000);
    for i in 0..500u64 {
        rig.transport.play(plan.clone(), i * 480, 96_000);
    }
    rig.transport.stop();
    rig.fake.advance_ms(50);
    rig.fake.skip_wakes(0);
    rig.fake.advance_ms(50);
    assert!(!rig.fake.is_running(), "the newest command, the stop, won");
    assert_eq!(rig.fake.take_captured().len(), 0, "and no sound of the superseded plays reached the device");
    assert_eq!(rig.transport.reading(), Reading::Stopped);
    // Every superseded plan came back to the transport to be freed elsewhere: only the test and the plan itself hold it now.
    let deadline = Instant::now() + Duration::from_secs(5);
    while Arc::strong_count(&plan) > 1 {
        assert!(Instant::now() < deadline, "the reclaimer kept {} references", Arc::strong_count(&plan));
        rig.transport.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
}

struct Spy(Arc<Mutex<Vec<String>>>);

impl Drop for Spy {
    fn drop(&mut self) {
        self.0.lock().unwrap().push(std::thread::current().name().unwrap_or("unnamed").to_string());
    }
}

#[test]
fn a_large_buffer_is_freed_on_neither_the_output_thread_nor_the_interface_thread() {
    let drops = Arc::new(Mutex::new(Vec::new()));
    let make = |spy: Spy| {
        let bytes = tone(1.0);
        let header = parse_wave(&bytes).unwrap();
        let source = WavSource::new(header, Arc::new(SourceBytes::held(bytes, Box::new(spy))));
        let clip = styk_core::audio::Clip { asset_id: Arc::from("a"), start: 0.0, offset: 0.0, duration: 1.0, gain: 1.0, fade_in: 0.0, fade_out: 0.0 };
        Arc::new(MixPlan::new(vec![PlanClip { clip, source }]))
    };
    let (first, second) = (make(Spy(drops.clone())), make(Spy(drops.clone())));
    let mut rig = rig(config());
    rig.transport.play(first, 0, 48_000);
    rig.fake.advance_ms(60);
    rig.transport.play(second, 0, 48_000);
    rig.fake.advance_ms(60);
    rig.transport.stop();
    rig.fake.advance_ms(60);
    let deadline = Instant::now() + Duration::from_secs(5);
    while drops.lock().unwrap().len() < 2 {
        assert!(Instant::now() < deadline, "the buffers were not freed");
        rig.transport.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    let names = drops.lock().unwrap().clone();
    assert!(names.iter().all(|n| n == "styk audio reclaim"), "freed on {names:?}");
}

#[test]
fn a_prepare_that_finishes_after_a_stop_never_starts_anything() {
    let decoder = TestDecoder::new(Behavior::Gated);
    let audio = state(&[("a", b"not a wav", 1.0)], &[("a", 0.0, 0.0, 1.0, 1.0)]);
    let mut rig = rig_with(config(), decoder.clone(), BIG, true);
    rig.transport.play_range(&audio, 0.0, 1.0);
    let deadline = Instant::now() + Duration::from_secs(5);
    while decoder.calls.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    rig.transport.stop();
    decoder.open_gate();
    // The decode completes; its result is for a job that is no longer current.
    std::thread::sleep(Duration::from_millis(200));
    for _ in 0..50 {
        assert!(rig.transport.poll().iter().all(|e| !matches!(e, Event::Started { .. } | Event::Ready { .. })), "a stale plan was accepted");
        std::thread::sleep(Duration::from_millis(2));
    }
    rig.fake.advance_ms(100);
    assert_eq!(rig.fake.starts(), 0, "the device never started");
    assert_eq!(rig.transport.reading(), Reading::Stopped);
}

#[test]
fn a_newer_prepare_cancels_that_one_job_and_the_older_result_is_dropped() {
    let decoder = TestDecoder::new(Behavior::Gated);
    let audio = state(&[("a", b"not a wav", 1.0)], &[("a", 0.0, 0.0, 1.0, 1.0)]);
    let mut rig = rig_with(config(), decoder.clone(), BIG, true);
    let first = rig.transport.prepare(&audio, 0.0, 1.0, Then::Hold);
    let second = rig.transport.prepare(&audio, 0.0, 1.0, Then::Hold);
    assert_ne!(first, second);
    decoder.open_gate();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut ready = Vec::new();
    while ready.is_empty() {
        assert!(Instant::now() < deadline);
        for event in rig.transport.poll() {
            if let Event::Ready { job, .. } = event {
                ready.push(job);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    std::thread::sleep(Duration::from_millis(100));
    for event in rig.transport.poll() {
        if let Event::Ready { job, .. } = event {
            ready.push(job);
        }
    }
    assert_eq!(ready, vec![second], "only the current job is reported");
}

#[test]
fn cancelling_wakes_a_decoder_that_is_blocked() {
    cancellation_handshake();
}

#[test]
#[ignore = "quiet-machine latency gate: cargo test -p styk-core quiet_gate_transport_cancel -- --ignored --test-threads=1"]
fn quiet_gate_transport_cancel() {
    let elapsed = cancellation_handshake();
    assert!(elapsed < Duration::from_millis(100), "stop does not wait for the decoder: {elapsed:?}");
}

fn cancellation_handshake() -> Duration {
    use std::sync::mpsc::{channel, Receiver, Sender};
    const GUARD: Duration = Duration::from_secs(120);
    struct Decoder {
        entered: Sender<()>,
        cancelled: Sender<()>,
        release: Mutex<Receiver<()>>,
    }
    impl AudioDecoder for Decoder {
        fn decode(&self, _: &[u8], _: f64, _: &mut dyn FnMut(u64) -> Result<(), AudioError>, cancel: &Cancel) -> Result<Vec<u8>, AudioError> {
            let (wake, woken) = channel();
            cancel.on_cancel(move || { wake.send(()).unwrap(); });
            self.entered.send(()).unwrap();
            woken.recv_timeout(GUARD).expect("stop wakes the blocked decoder");
            self.cancelled.send(()).unwrap();
            // Observing cancellation is not completion: the store still owns the reservation.
            self.release.lock().unwrap().recv_timeout(GUARD).expect("allow decoder to return");
            Err(AudioError::Cancelled)
        }
    }
    let (entered, ready) = channel();
    let (cancelled, observed) = channel();
    let (release, gate) = channel();
    let decoder = Arc::new(Decoder { entered, cancelled, release: Mutex::new(gate) });
    let audio = state(&[("a", b"not a wav", 1.0)], &[("a", 0.0, 0.0, 1.0, 1.0)]);
    let mut rig = rig_with(config(), decoder, BIG, true);
    rig.transport.prepare(&audio, 0.0, 1.0, Then::Hold);
    ready.recv_timeout(GUARD).expect("decoder registered its cancellation wake");
    let reserved = rig.transport.store().budget().used();
    assert!(reserved > 0);
    let started = Instant::now();
    rig.transport.stop();
    let elapsed = started.elapsed();
    observed.recv_timeout(GUARD).expect("decoder acknowledged cancellation");
    assert_eq!(rig.transport.store().budget().used(), reserved, "bytes remain accounted until decode returns");
    // An empty prepare on the same serial worker acknowledges that the cancelled call has unwound.
    // No decode/allocation is needed, and the old job must never be reported as Ready.
    let sentinel = rig.transport.prepare(&state(&[], &[]), 0.0, 1.0, Then::Hold);
    release.send(()).unwrap();
    let deadline = Instant::now() + GUARD;
    loop {
        let events = rig.transport.poll();
        if !events.is_empty() {
            assert_eq!(events.len(), 1);
            assert!(matches!(&events[0], Event::Ready { job, .. } if *job == sentinel), "{events:?}");
            break;
        }
        assert!(Instant::now() < deadline, "the worker did not acknowledge cleanup");
        std::thread::yield_now();
    }
    assert_eq!(rig.transport.store().budget().used(), 0, "the cancelled decode gave its reservation back");
    elapsed
}

// ---- scrub, loss, no sound ---------------------------------------------------------------------------------------------

#[test]
fn scrub_retriggers_no_sooner_than_100_ms_and_plays_an_80_ms_slice_with_no_ramp() {
    let audio = state(&[("a", &tone(3.0), 3.0)], &[("a", 0.0, 0.0, 3.0, 1.0)]);
    let mut rig = rig(config());
    assert!(rig.transport.scrub(&audio, 1.0).is_some());
    rig.until_started();
    rig.step_ms(30);
    assert!(rig.transport.scrub(&audio, 1.05).is_none(), "30 ms later is too soon");
    rig.step_ms(60);
    assert!(rig.transport.scrub(&audio, 1.05).is_none(), "90 ms later is too soon");
    rig.step_ms(20);
    assert!(rig.transport.scrub(&audio, 1.1).is_some(), "110 ms later retriggers");
    rig.until_started();
    rig.fake.take_captured();
    rig.fake.advance_ms(1);
    let first = rig.fake.take_captured();
    let mut expected = vec![0.0f32; 960 * 2];
    plan_of(&audio, 1.1, 1.18).mix(52_800, &mut expected).unwrap();
    assert!(same_bits(&first, &expected), "the slice is the mixer output with a hard cut, not ramped");
    rig.fake.advance_ms(300);
    assert!(rig.transport.has_ended(), "the slice is 80 ms long");
    let (sample, _) = rig.running().unwrap();
    assert_eq!(sample, 52_800.0 + 3_840.0);
    rig.transport.end_scrub();
    rig.fake.advance_ms(5);
    assert!(!rig.fake.is_running(), "release stops within a period");
}

#[test]
fn a_lost_device_is_reported_and_playback_falls_back_without_a_panic() {
    let audio = state(&[("a", &tone(2.0), 2.0)], &[("a", 0.0, 0.0, 2.0, 1.0)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 0.0, 2.0);
    rig.until_started();
    rig.fake.advance_ms(100);
    rig.fake.lose_device();
    let events = rig.transport.poll();
    assert!(events.iter().any(|e| matches!(e, Event::DeviceLost)), "{events:?}");
    assert!(rig.transport.device_lost());
    assert_eq!(rig.transport.reading(), Reading::Stopped);
    rig.transport.stop();
    rig.fake.advance_ms(50);
    // The frame scheduler follows a wall clock from the current tick meanwhile.
    let wall = WallClock::start(rig.fake.host_clock(), 1.5);
    rig.fake.advance_ms(250);
    assert!((wall.media_time().unwrap() - 1.75).abs() < 1e-9);
}

#[test]
fn an_output_that_cannot_open_is_an_error_not_a_silent_transport() {
    let (mut output, _fake) = FakeOutput::new(config(), false);
    output.fail_open = Some(AudioError::Unavailable("no audio device".into()));
    let result = AudioTransport::new(thread_spawner(), Box::new(output), Arc::new(NoClock), TestDecoder::new(Behavior::Silence), BIG);
    assert_eq!(result.err(), Some(AudioError::Unavailable("no audio device".into())));
}

struct NoClock;

impl HostClock for NoClock {
    fn now_ns(&self) -> u64 {
        0
    }
}

// ---- memory ------------------------------------------------------------------------------------------------------------

/// A state of `n` recordings, each `seconds` long and needing the decoder (not WAVs), each in one clip.
fn many(n: usize, seconds: f64) -> AudioState {
    let ids: Vec<String> = (0..n).map(|i| format!("r{i}")).collect();
    let assets: Vec<(&str, &[u8], f64)> = ids.iter().map(|id| (id.as_str(), &b"not a wav"[..], seconds)).collect();
    let clips: Vec<(&str, f64, f64, f64, f64)> = ids.iter().map(|id| (id.as_str(), 0.0, 0.0, seconds, 0.1)).collect();
    state(&assets, &clips)
}

#[test]
fn an_active_mix_over_the_budget_is_refused_explicitly_and_the_cache_is_released() {
    // Each recording decodes to 192,044 bytes; the limit holds two.
    let limit = 2 * 192_044 + 1000;
    let decoder = TestDecoder::new(Behavior::Silence);
    let mut rig = rig_with(config(), decoder.clone(), limit, false);
    rig.transport.prepare(&many(2, 1.0), 0.0, 1.0, Then::Hold);
    let plan = loop {
        if let Some(Event::Ready { plan, .. }) = rig.transport.poll().into_iter().next() {
            break plan;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(rig.transport.store().budget().used(), 2 * 192_044 + 2 * 9 - 2 * 9, "two decoded recordings are held, nothing else");
    drop(plan);
    rig.transport.prepare(&many(3, 1.0), 0.0, 1.0, Then::Hold);
    let error = loop {
        if let Some(Event::Failed { error, .. }) = rig.transport.poll().into_iter().next() {
            break error;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(matches!(error, AudioError::OverBudget { .. }), "{error:?}");
    assert!(error.to_string().contains("exceeds"), "{error}");
    assert!(rig.transport.store().budget().used() <= limit);
    assert_eq!(rig.transport.store().cached(), 0, "the cache of unpinned recordings was released, as today");
    assert_eq!(rig.transport.store().budget().used(), 0, "nothing is half held after the refusal");
}

#[test]
fn a_playing_plan_keeps_its_evicted_buffers_accounted_until_it_lets_go() {
    let limit = 2 * 192_044 + 1000;
    let mut rig = rig_with(config(), TestDecoder::new(Behavior::Silence), limit, false);
    let first = many(2, 1.0);
    rig.transport.prepare(&first, 0.0, 1.0, Then::Hold);
    let plan = loop {
        if let Some(Event::Ready { plan, .. }) = rig.transport.poll().into_iter().next() {
            break plan;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    rig.transport.play(plan.clone(), 0, 48_000);
    // A different pair of recordings needs room, and the playing plan holds the old two: refused, not freed under it.
    let other = state(&[("x0", b"not a wav", 1.0), ("x1", b"not a wav", 1.0)], &[("x0", 0.0, 0.0, 1.0, 0.1), ("x1", 0.0, 0.0, 1.0, 0.1)]);
    rig.transport.prepare(&other, 0.0, 1.0, Then::Hold);
    let error = loop {
        if let Some(Event::Failed { error, .. }) = rig.transport.poll().into_iter().next() {
            break error;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(matches!(error, AudioError::OverBudget { .. }));
    assert!(rig.transport.store().budget().used() >= 2 * 192_044, "the playing plan's buffers are still counted");
    rig.transport.stop();
    rig.fake.advance_ms(20);
    rig.transport.store().release_unpinned();
    assert!(rig.transport.store().budget().used() >= 2 * 192_044, "the plan the test still holds keeps its buffers");
    drop(plan);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        rig.transport.store().release_unpinned();
        if rig.transport.store().budget().used() == 0 {
            break;
        }
        assert!(Instant::now() < deadline, "the budget never recovered: {}", rig.transport.store().budget().used());
        rig.transport.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn concurrent_prepares_never_hold_more_than_the_limit() {
    let limit = 3 * 192_044 + 5000;
    let decoder = TestDecoder::new(Behavior::Silence);
    let store = styk_core::audio::SourceStore::new(styk_core::audio::Budget::new(limit), decoder);
    let done = Arc::new(AtomicBool::new(false));
    let watcher = {
        let (store, done) = (store.clone(), done.clone());
        std::thread::spawn(move || {
            let mut most = 0;
            while !done.load(Ordering::SeqCst) {
                most = most.max(store.budget().used());
            }
            most
        })
    };
    let workers: Vec<_> = (0..4)
        .map(|t| {
            let store = store.clone();
            std::thread::spawn(move || {
                for round in 0..20 {
                    let audio = many(2 + (t + round) % 3, 1.0);
                    let _ = styk_core::audio::build_plan(&store, &audio, 0.0, 1.0, &Cancel::new());
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    done.store(true, Ordering::SeqCst);
    let most = watcher.join().unwrap();
    assert!(most <= limit, "the budget held {most} of {limit}");
}

#[test]
fn a_decode_refused_by_the_budget_never_allocates_its_output() {
    // The decoder is asked to reserve the output size first and its refusal ends the decode before anything is read.
    let limit = 100_000;
    let decoder = TestDecoder::new(Behavior::Silence);
    let store = styk_core::audio::SourceStore::new(styk_core::audio::Budget::new(limit), decoder.clone());
    let result = styk_core::audio::build_plan(&store, &many(1, 1.0), 0.0, 1.0, &Cancel::new());
    assert!(matches!(result.err(), Some(AudioError::OverBudget { .. })));
    assert_eq!(store.budget().used(), 0);
    assert_eq!(decoder.calls.load(Ordering::SeqCst), 0, "refused before the decoder was started: the estimate alone does not fit");
}

#[test]
fn at_the_real_limit_two_thirty_minute_recordings_fit_and_a_third_is_refused_with_todays_message() {
    use styk_core::audio::store::decoded_bytes;
    // Three 30-minute recordings are about 989 MiB decoded, over the 768 MiB limit (review finding 5); nothing is allocated here,
    // the budget counts.
    let budget = Budget::new(CACHE_BYTES);
    let thirty_minutes = decoded_bytes(1800.0);
    let first = budget.reserve(thirty_minutes).expect("one fits");
    let _second = budget.reserve(thirty_minutes).expect("two fit (691 MB of 805 MB)");
    let refused = budget.reserve(thirty_minutes).err().expect("three do not");
    assert!(matches!(refused, AudioError::OverBudget { limit, .. } if limit == CACHE_BYTES));
    assert_eq!(refused.to_string(), "the active audio mix exceeds the 768 MiB limit");
    assert_eq!(budget.used(), 2 * thirty_minutes, "a refusal takes nothing");
    drop(first);
    assert!(budget.reserve(thirty_minutes).is_ok(), "what was given back can be used again");
}

#[test]
fn a_stall_stops_the_sound_and_the_restart_re_anchors_at_the_current_tick() {
    let audio = state(&[("a", &tone(4.0), 4.0)], &[("a", 0.0, 0.0, 4.0, 1.0)]);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 0.0, 4.0);
    rig.until_started();
    rig.fake.advance_ms(400);
    let (before, _) = rig.running().unwrap();
    // The next frame is not ready: the transport stops the audio and holds the frame for half a second.
    rig.transport.stop();
    rig.fake.advance_ms(500);
    assert_eq!(rig.transport.media_time(), None);
    assert_eq!(rig.transport.reading(), Reading::Stopped);
    assert_eq!(rig.fake.queued_frames(), 0);
    // The frame is ready: play again from the tick the frame holds. The clock is valid again after the start latency.
    let tick = (before / RATE * 24.0).floor() / 24.0;
    rig.transport.play_range(&audio, tick, 4.0);
    rig.until_started();
    let restarted_at = rig.fake.host_ns();
    rig.fake.advance_ms(1);
    assert_eq!(rig.transport.reading(), Reading::Starting);
    rig.fake.advance(restarted_at + 20_000_000 + 80_000_000 - rig.fake.host_ns());
    let (sample, held) = rig.running().unwrap();
    assert!(!held && (sample - (tick * RATE + 80.0 * 48.0)).abs() <= 2.0, "{sample} from tick {tick}");
}

// ---- the clock when the thread is preempted inside a wake ------------------------------------------------------------------

/// The clock names the project sample the device is playing: the frame the fake plays now is that sample of the mix.
fn assert_the_clock_is_true(rig: &Rig, plan: &MixPlan, what: &str) {
    let Some((sample, _)) = rig.running() else { panic!("{what}: the clock is not running: {:?}", rig.transport.reading()) };
    let heard = rig.fake.heard_content_now().unwrap_or_else(|| panic!("{what}: the device plays nothing that was written"));
    let first = (sample.floor() as i64 - 3).max(0) as u64;
    let mut window = vec![0.0f32; 12];
    plan.mix(first, &mut window).unwrap();
    let found = (0..6).any(|i| window[i * 2].to_bits() == heard[0].to_bits() && window[i * 2 + 1].to_bits() == heard[1].to_bits());
    assert!(found, "{what}: the clock says sample {sample} but the device is playing a different one");
}

fn playing_steadily() -> (Rig, Arc<MixPlan>) {
    let audio = state(&[("a", &tone(6.0), 6.0)], &[("a", 0.0, 0.0, 6.0, 1.0)]);
    let plan = plan_of(&audio, 0.0, 6.0);
    let mut rig = rig(config());
    rig.transport.play_range(&audio, 0.0, 6.0);
    rig.until_started();
    rig.fake.advance_ms(300);
    assert_the_clock_is_true(&rig, &plan, "before any fault");
    (rig, plan)
}

#[test]
fn a_preemption_after_the_position_read_does_not_misalign_the_clock() {
    // 480 frames are queued when the wake reads the position; the padding query then takes 700 frames of time, so the device
    // plays them and 220 frames of silence before the thread looks again.
    let (mut rig, plan) = playing_steadily();
    rig.fake.delay_in_padding(700);
    rig.fake.advance_ms(40);
    assert!(rig.transport.underruns() >= 1);
    rig.fake.advance_ms(150);
    assert_the_clock_is_true(&rig, &plan, "after a delay inside the padding query");
    rig.step_ms(400);
    assert_the_clock_is_true(&rig, &plan, "400 ms later");
}

#[test]
fn a_preemption_before_the_submit_does_not_misalign_the_clock() {
    // The wake saw a healthy queue (480 frames); the thread is preempted for 700 frames before it submits the block.
    let (mut rig, plan) = playing_steadily();
    rig.fake.delay_in_write(700);
    rig.fake.advance_ms(40);
    assert!(rig.transport.underruns() >= 1, "the dry device was noticed");
    rig.fake.advance_ms(150);
    assert_the_clock_is_true(&rig, &plan, "after a delay before the submit");
    rig.step_ms(400);
    assert_the_clock_is_true(&rig, &plan, "400 ms later");
}

#[test]
fn the_scrub_throttle_is_kept_across_releases_and_its_boundary_is_strict() {
    // Today: the retrigger needs more than 100 ms since the last one, and stopAudioScrub() leaves audioScrubAt alone.
    let audio = state(&[("a", &tone(3.0), 3.0)], &[("a", 0.0, 0.0, 3.0, 1.0)]);
    let mut rig = rig(config());
    assert!(rig.transport.scrub(&audio, 1.0).is_some());
    rig.until_started();
    rig.step_ms(20);
    rig.transport.end_scrub();
    assert!(rig.transport.scrub(&audio, 1.0).is_none(), "released and started again 20 ms later: still throttled");
    rig.step_ms(80);
    assert!(rig.transport.scrub(&audio, 1.0).is_none(), "exactly 100 ms is not more than 100 ms");
    rig.step_ms(1);
    assert!(rig.transport.scrub(&audio, 1.0).is_some(), "101 ms is");
}

#[test]
fn a_stalled_output_and_thousands_of_commands_keep_the_reclaim_backlog_bounded_and_free_every_plan() {
    let audio = state(&[("a", &tone(2.0), 2.0)], &[("a", 0.0, 0.0, 2.0, 1.0)]);
    let mut rig = rig(config());
    let plan = plan_of(&audio, 0.0, 2.0);
    // The output thread never wakes: every command replaces the unread one, and the replaced command comes back to be freed.
    rig.fake.skip_wakes(1_000_000);
    let mut most = 0;
    for i in 0..20_000u64 {
        rig.transport.play(plan.clone(), i, 96_000);
        most = most.max(rig.transport.reclaim_backlog());
    }
    assert!(most <= 256, "the backlog reached {most}");
    // A burst faster than the freeing thread can drain is visible (counted) and recoverable; at the pace of a person it never happens.
    let burst_overflows = rig.transport.reclaim_overflows();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(&plan) > 2 {
        assert!(Instant::now() < deadline, "{} references are still held", Arc::strong_count(&plan));
        rig.transport.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    for i in 0..500u64 {
        rig.transport.play(plan.clone(), i, 96_000);
        std::thread::sleep(Duration::from_micros(300));
    }
    assert_eq!(rig.transport.reclaim_overflows(), burst_overflows, "at a human pace nothing is freed on the caller");
}

#[test]
fn the_background_tasks_start_through_the_spawner_and_a_spawner_that_fails_fails_the_open() {
    use styk_services::ManualSpawner;
    // Nothing starts until the spawner runs it: the transport asked for a named task for each of its two background jobs.
    let spawner = Arc::new(ManualSpawner::new());
    let (output, fake) = FakeOutput::new(config(), false);
    let transport = AudioTransport::new(spawner.clone(), Box::new(output), fake.host_clock(), TestDecoder::new(Behavior::Silence), BIG).expect("the fake opens");
    let mut names = spawner.names();
    names.sort();
    assert_eq!(names, ["styk audio prepare", "styk audio reclaim"]);
    // Closing asks for a third task, to free everything elsewhere.
    drop(transport);
    let mut names = spawner.names();
    names.sort();
    assert_eq!(names, ["styk audio close", "styk audio prepare", "styk audio reclaim"]);

    struct Refusing;
    impl styk_services::Spawner for Refusing {
        fn spawn(&self, _name: &str, _job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
            Err(styk_services::SpawnError("no threads".into()))
        }
    }
    let (output, fake) = FakeOutput::new(config(), false);
    let result = AudioTransport::new(Arc::new(Refusing), Box::new(output), fake.host_clock(), TestDecoder::new(Behavior::Silence), BIG);
    assert!(matches!(result.err(), Some(AudioError::Io(message)) if message.contains("no threads")));
}
