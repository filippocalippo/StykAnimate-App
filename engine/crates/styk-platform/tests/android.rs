//! Android's services on a real device: sound out of AAudio with its clock, recordings through the media codec, the
//! system's fonts, the text environment. Built for the device and run there by `node scripts/android.mjs native-test -p
//! styk-platform --test android --serial ID` (`docs/ANDROID.md`, "Platform services"); elsewhere it is empty.
//!
//! The sound tests play a 440 Hz tone at -40 dBFS for at most a few seconds, at the phone's own volume. They print what they
//! measured (`measured: …` lines) for the record; the limits they assert are stated beside each.
#![cfg(target_os = "android")]

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use styk_platform::android::audio::{AaudioOutput, MediaDecoder, MonotonicClock};
use styk_platform::android::environment::{read_configuration, AndroidTextEnvironment};
use styk_platform::android::fonts::{system_fonts, AndroidFonts};
use styk_services::audio::{AudioOutput, HostClock, Next, Reading, RenderResult, RenderSource};
use styk_services::fonts::FontService;
use styk_services::text_environment::TextEnvironment;
use styk_services::Cancel;

/// A quiet tone from project sample `from` to `end`, then silence that holds at `end`. A seek is a new generation.
struct Tone {
    next: i64,
    end: i64,
    generation: u64,
    seek: Arc<AtomicI64>,
}

const AMPLITUDE: f32 = 0.01;

impl Tone {
    fn new(end: i64) -> (Tone, Arc<AtomicI64>) {
        let seek = Arc::new(AtomicI64::new(-1));
        (Tone { next: 0, end, generation: 1, seek: seek.clone() }, seek)
    }
    fn seek(&mut self) -> Option<RenderResult> {
        let to = self.seek.swap(-1, Ordering::SeqCst);
        (to >= 0).then(|| {
            self.next = to;
            self.generation += 1;
            RenderResult { next: Next::Restart, generation: self.generation, playing_frames: 0, project_start: 0, held_at: 0 }
        })
    }
}

impl RenderSource for Tone {
    fn render(&mut self, out: &mut [f32]) -> RenderResult {
        if let Some(restart) = self.seek() {
            return restart;
        }
        let frames = out.len() / 2;
        let start = self.next;
        let playing = (self.end - start).clamp(0, frames as i64) as usize;
        for (i, frame) in out.chunks_exact_mut(2).enumerate() {
            let value = if i < playing { AMPLITUDE * (2.0 * std::f32::consts::PI * 440.0 * ((start + i as i64) % 48_000) as f32 / 48_000.0).sin() } else { 0.0 };
            frame[0] = value;
            frame[1] = value;
        }
        self.next += playing as i64;
        RenderResult { next: Next::Continue, generation: self.generation, playing_frames: playing as u32, project_start: start, held_at: self.end }
    }
    fn poll(&mut self) -> RenderResult {
        self.seek().unwrap_or(RenderResult { next: Next::Continue, generation: self.generation, playing_frames: 0, project_start: 0, held_at: 0 })
    }
    fn rewind(&mut self, frames: u32) {
        self.next -= frames as i64;
    }
    fn retire(&mut self) -> Box<dyn Send> {
        Box::new(())
    }
}

/// One phone, one sound test at a time.
static DEVICE: Mutex<()> = Mutex::new(());

fn reading(output: &AaudioOutput) -> (Reading, u64) {
    let clock = output.clock();
    let state = clock.load().expect("a consistent clock");
    let now = MonotonicClock.now_ns();
    (state.reading(now, state.generation), now)
}

fn sample(reading: Reading) -> Option<f64> {
    match reading {
        Reading::Running { sample, .. } => Some(sample),
        _ => None,
    }
}

/// Waits until the clock runs (the first frame was heard), at most `limit`.
fn until_running(output: &AaudioOutput, limit: Duration) -> (f64, u64) {
    let started = Instant::now();
    loop {
        if let (Reading::Running { sample, .. }, now) = reading(output) {
            return (sample, now);
        }
        assert!(started.elapsed() < limit, "the clock did not start within {limit:?}: {:?}", reading(output).0);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn two_seconds_of_a_quiet_tone_play_and_the_clock_follows_them() {
    let _phone = DEVICE.lock().unwrap_or_else(|e| e.into_inner());
    let mut output = AaudioOutput::new().unwrap();
    let (tone, _) = Tone::new(2 * 48_000);
    let info = output.open(Box::new(tone)).expect("an output opens");
    println!("measured: output {info:?}, {:?}", output.opened().unwrap());
    let asked = MonotonicClock.now_ns();
    output.control().activate();
    let (first, first_at) = until_running(&output, Duration::from_secs(1));
    // The latency from asking for sound to the first frame reaching the speaker: the clock's own anchor, the time its
    // position counts from.
    let state = output.clock().load().unwrap();
    let heard_from = state.host_ns as f64 - state.position as f64 * 1e9 / state.frequency as f64;
    let latency_ms = (heard_from - asked as f64) / 1e6;
    println!("measured: latency from activation to the first frame heard {latency_ms:.1} ms (first reading {first:.0} at +{:.1} ms)", (first_at - asked) as f64 / 1e6);
    assert!((0.0..400.0).contains(&latency_ms), "latency {latency_ms} ms");
    // Readings over the tone, 10 ms apart: the clock advances as wall time does.
    let mut readings = Vec::new();
    while readings.len() < 170 {
        std::thread::sleep(Duration::from_millis(10));
        let (now_reading, now) = reading(&output);
        if let Some(s) = sample(now_reading) {
            readings.push((s, now));
        }
    }
    let (s0, t0) = readings[0];
    let (s1, t1) = *readings.last().unwrap();
    let wall = (t1 - t0) as f64 / 1e9;
    let heard = (s1 - s0) / 48_000.0;
    let drift_ms = (heard - wall) * 1e3;
    // The worst step between consecutive readings against the wall time between them.
    let jitter_ms = readings.windows(2).map(|w| ((w[1].0 - w[0].0) / 48.0 - (w[1].1 - w[0].1) as f64 / 1e6).abs()).fold(0.0, f64::max);
    println!("measured: over {wall:.3} s of wall time the clock advanced {heard:.4} s: drift {drift_ms:+.2} ms, worst 10 ms step off by {jitter_ms:.2} ms");
    // Limit: the clock and the monotonic clock agree within 5 ms over 1.7 s, and no 10 ms step is off by more than 5 ms.
    assert!(drift_ms.abs() < 5.0, "drift {drift_ms} ms");
    assert!(jitter_ms < 5.0, "jitter {jitter_ms} ms");
    // The end: the clock holds at the end of the tone, two seconds of project time.
    let ended = Instant::now();
    loop {
        if let (Reading::Running { sample, held: true }, _) = reading(&output) {
            assert_eq!(sample, 96_000.0);
            break;
        }
        assert!(ended.elapsed() < Duration::from_secs(1), "the tone did not end: {:?}", reading(&output).0);
        std::thread::sleep(Duration::from_millis(5));
    }
    let underruns = output.clock().load().unwrap().underruns;
    let counters = output.counters();
    println!("measured: underruns {underruns}, AAudio xruns {}, streams {}, audio priority {}", counters.xruns, counters.streams, counters.audio_priority);
    assert_eq!(underruns, 0, "the stream ran dry");
    output.close();
}

#[test]
fn a_seek_starts_a_new_epoch_on_the_same_stream() {
    let _phone = DEVICE.lock().unwrap_or_else(|e| e.into_inner());
    let mut output = AaudioOutput::new().unwrap();
    let (tone, seek) = Tone::new(48_000 * 60);
    output.open(Box::new(tone)).unwrap();
    output.control().activate();
    until_running(&output, Duration::from_secs(1));
    std::thread::sleep(Duration::from_millis(400));
    // Seek to 10 s: a pause, a flush and a new epoch on the stream that is open (no new stream).
    seek.store(480_000, Ordering::SeqCst);
    output.control().wake();
    let asked = Instant::now();
    let (first, _) = loop {
        if let (Reading::Running { sample, .. }, now) = reading(&output) {
            if sample >= 480_000.0 {
                break (sample, now);
            }
        }
        assert!(asked.elapsed() < Duration::from_secs(1), "the seek was not heard: {:?}", reading(&output).0);
        std::thread::sleep(Duration::from_millis(1));
    };
    let seek_ms = asked.elapsed().as_secs_f64() * 1e3;
    std::thread::sleep(Duration::from_millis(500));
    let (after, _) = reading(&output);
    let advanced = (sample(after).unwrap() - first) / 48_000.0;
    println!("measured: the seek was heard after {seek_ms:.1} ms; 500 ms later the clock advanced {:.1} ms", advanced * 1e3);
    // Limit: the new epoch's clock moves with time from its first heard frame (within 20 ms of the 500 ms slept).
    assert!((advanced - 0.5).abs() < 0.02, "advanced {advanced} s");
    assert_eq!(output.counters().streams, 1);
    output.close();
}

#[test]
fn a_disconnected_stream_is_replaced_and_playback_goes_on() {
    let _phone = DEVICE.lock().unwrap_or_else(|e| e.into_inner());
    let mut output = AaudioOutput::new().unwrap();
    let (tone, _) = Tone::new(48_000 * 60);
    output.open(Box::new(tone)).unwrap();
    output.control().activate();
    until_running(&output, Duration::from_secs(1));
    std::thread::sleep(Duration::from_millis(300));
    let before = output.clock().load().unwrap().underruns;
    // What AAudio does when headphones are pulled (the stream answers DISCONNECTED from then on).
    let pulled = Instant::now();
    output.simulate_disconnect();
    let back = loop {
        let counters = output.counters();
        if counters.replacements == 1 {
            if let (Reading::Running { .. }, _) = reading(&output) {
                let state = output.clock().load().unwrap();
                if state.underruns > before {
                    break pulled.elapsed();
                }
            }
        }
        assert!(pulled.elapsed() < Duration::from_secs(2), "playback did not come back: {:?}, {:?}", output.counters(), reading(&output).0);
        std::thread::sleep(Duration::from_millis(1));
    };
    let (s0, t0) = until_running(&output, Duration::from_secs(1));
    std::thread::sleep(Duration::from_millis(500));
    let (r1, t1) = reading(&output);
    let advanced = (sample(r1).unwrap() - s0) / 48_000.0;
    let wall = (t1 - t0) as f64 / 1e9;
    println!("measured: a disconnected stream was replaced and heard again after {:.1} ms; then {:.1} ms of clock over {:.1} ms", back.as_secs_f64() * 1e3, advanced * 1e3, wall * 1e3);
    assert!(!output.control().is_lost(), "a replaced device is not a lost one");
    assert_eq!(output.counters().streams, 2);
    assert!((advanced - wall).abs() < 0.02, "advanced {advanced} s in {wall} s");
    output.close();
}

fn fixture(name: &str) -> Vec<u8> {
    match name {
        "tone-44k-stereo.mp3" => include_bytes!("fixtures/audio/tone-44k-stereo.mp3").to_vec(),
        "tone-32k-mono.m4a" => include_bytes!("fixtures/audio/tone-32k-mono.m4a").to_vec(),
        "tone-48k-stereo.ogg" => include_bytes!("fixtures/audio/tone-48k-stereo.ogg").to_vec(),
        "tone-48k-stereo.opus" => include_bytes!("fixtures/audio/tone-48k-stereo.opus").to_vec(),
        _ => unreachable!(),
    }
}

/// The 16-bit stereo frames of a WAV the pipeline wrote (a 44-byte header).
fn frames(wav: &[u8]) -> Vec<[i16; 2]> {
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..16], b"WAVEfmt ");
    assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 2, "stereo");
    assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 48_000);
    wav[44..].chunks_exact(4).map(|c| [i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]])]).collect()
}

fn rms(frames: &[[i16; 2]]) -> f64 {
    (frames.iter().map(|f| (f[0] as f64 / 32768.0).powi(2)).sum::<f64>() / frames.len().max(1) as f64).sqrt()
}

#[test]
fn recordings_decode_to_their_length_with_their_sound() {
    // name, the recording's channels and rate, the frames at 48 kHz FFmpeg 7.0 gives for it on the desktop, and whether the
    // phone must give its true length exactly: every fixture is two seconds of tone encoded (96,000 frames at 48 kHz, what
    // Chromium's and Firefox's decoders give for all four). The MP3 and the AAC file state their priming and padding (the LAME
    // header, the MP4 edit list) and are cut by them; Ogg's last-packet trimming is not something a media codec is told, so
    // Vorbis and Opus need only come within the core's slack for decoders (100 ms).
    let cases = [("tone-44k-stereo.mp3", 2, 44_100, 96_000, true), ("tone-32k-mono.m4a", 1, 32_000, 96_768, true), ("tone-48k-stereo.ogg", 2, 48_000, 96_000, false), ("tone-48k-stereo.opus", 2, 48_000, 96_000, false)];
    for (name, channels, rate, ffmpeg, exact) in cases {
        let original = fixture(name);
        let mut reserved = Vec::new();
        let started = Instant::now();
        let (wav, report) = MediaDecoder::new()
            .decode_with_report(&original, 2.0, &mut |bytes| {
                reserved.push(bytes);
                Ok(())
            }, &Cancel::new())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let took = started.elapsed();
        let frames = frames(&wav);
        let level = rms(&frames);
        let true_ms = (frames.len() as f64 - 96_000.0) / 48.0;
        let ffmpeg_ms = (frames.len() as f64 - ffmpeg as f64) / 48.0;
        println!("measured: {name}: {} frames at 48 kHz in {:.1} ms ({true_ms:+.2} ms against its true length, {ffmpeg_ms:+.2} ms against FFmpeg's {ffmpeg}), level {:.1} dBFS, {report:?}", frames.len(), took.as_secs_f64() * 1e3, 20.0 * level.log10());
        assert_eq!((report.decoded.source_channels, report.decoded.source_rate), (channels, rate), "{name}");
        assert_eq!(wav.len(), 44 + frames.len() * 4);
        // Limits: the true length to a millisecond where the file states its priming and padding, else within the core's
        // slack; and the tone at its level: FFmpeg's sine at 1/8 of full scale (-21 dBFS RMS; -24 for the mono file on both
        // sides).
        let limit_ms = if exact { 1.0 } else { 100.0 };
        assert!(true_ms.abs() <= limit_ms, "{name}: {} frames, {true_ms:+.2} ms from two seconds", frames.len());
        let expected = if channels == 1 { -24.1 } else { -21.1 };
        assert!((20.0 * level.log10() - expected).abs() < 1.5, "{name}: level {} dBFS", 20.0 * level.log10());
        // The memory was reserved before the output grew to it.
        assert!(reserved.last().is_some_and(|&last| last >= wav.len() as u64), "{reserved:?}");
    }
}

#[test]
fn a_cancelled_decode_ends_promptly_and_what_is_not_sound_is_refused() {
    let cancel = Cancel::new();
    cancel.cancel();
    let result = MediaDecoder::new().decode_with_report(&fixture("tone-44k-stereo.mp3"), 2.0, &mut |_| Ok(()), &cancel);
    assert!(matches!(result, Err(styk_services::audio::AudioError::Cancelled)));
    for (what, bytes) in [("text", b"this is not a recording at all".to_vec()), ("half an mp3", fixture("tone-44k-stereo.mp3")[..300].to_vec())] {
        let result = MediaDecoder::new().decode_with_report(&bytes, 0.0, &mut |_| Ok(()), &Cancel::new());
        println!("measured: {what}: {:?}", result.as_ref().map(|(_, report)| report.decoded.frames));
        if what == "text" {
            assert!(result.is_err(), "text decoded");
        }
    }
    // The reservation's refusal ends the decode.
    let refused = MediaDecoder::new().decode_with_report(&fixture("tone-44k-stereo.mp3"), 2.0, &mut |_| Err(styk_services::audio::AudioError::OverBudget { needed: 1, limit: 0 }), &Cancel::new());
    assert!(matches!(refused, Err(styk_services::audio::AudioError::OverBudget { .. })));
}

/// The time to decode a three-minute MP3 (a file pushed with `--file three-minutes.mp3`; skipped without it), and a cancel
/// in the middle of it.
#[test]
fn a_three_minute_mp3_decodes_and_cancels_in_time() {
    let path = std::path::Path::new(&std::env::var("STYK_NATIVE_TEST_DIR").unwrap_or_else(|_| ".".into())).join("three-minutes.mp3");
    let Ok(original) = std::fs::read(&path) else {
        println!("skipped: {} is not there (push it with --file)", path.display());
        return;
    };
    let started = Instant::now();
    let (wav, report) = MediaDecoder::new().decode_with_report(&original, 180.0, &mut |_| Ok(()), &Cancel::new()).unwrap();
    let took = started.elapsed();
    println!("measured: three minutes of MP3 ({} KiB, {} Hz, {} channels) decoded to {} frames in {:.0} ms (float output {})", original.len() / 1024, report.decoded.source_rate, report.decoded.source_channels, report.decoded.frames, took.as_secs_f64() * 1e3, report.float);
    assert_eq!(wav.len(), 44 + report.decoded.frames as usize * 4);
    assert!((report.decoded.frames as i64 - 8_640_000).abs() <= 480, "{} frames", report.decoded.frames);
    let cancel = Cancel::new();
    let later = cancel.clone();
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        later.cancel();
        Instant::now()
    });
    let result = MediaDecoder::new().decode_with_report(&original, 180.0, &mut |_| Ok(()), &cancel);
    let ended = Instant::now();
    let cancelled_at = canceller.join().unwrap();
    let after_ms = ended.duration_since(cancelled_at).as_secs_f64() * 1e3;
    println!("measured: a decode cancelled after 200 ms returned {after_ms:.1} ms after the cancel");
    assert!(matches!(result, Err(styk_services::audio::AudioError::Cancelled)));
    // Limit: a cancel is seen within one wait for the codec (10 ms) and one buffer, 50 ms in all.
    assert!(after_ms < 50.0, "{after_ms} ms");
}

#[test]
fn the_phone_lists_fonts_the_text_tool_can_read() {
    let listed = system_fonts().expect("the font iterator (API 29) is there");
    let files: std::collections::BTreeSet<_> = listed.iter().map(|font| font.path.clone()).collect();
    let variable = listed.iter().filter(|font| font.axes > 0).count();
    let collections = files.iter().filter(|path| path.extension().is_some_and(|e| e == "ttc" || e == "otc")).count();
    let service = AndroidFonts::new();
    let started = Instant::now();
    let faces = service.list(&|| false).unwrap();
    let took = started.elapsed();
    let stats = service.stats();
    let mut families: Vec<String> = faces.iter().map(|face| face.family.clone()).collect();
    families.dedup();
    println!(
        "measured: the system lists {} fonts in {} files ({} with variation axes, {} collection files) under {:?}; the walk took {:.0} ms over {} folders and {} files ({} skipped) and gives {} faces in {} families: {:?}",
        listed.len(), files.len(), variable, collections, service.roots(), took.as_secs_f64() * 1e3, stats.directories, stats.candidates, stats.skipped, faces.len(), families.len(), families
    );
    assert!(!faces.is_empty(), "no usable face");
    // Every face reads back as a standalone font (a collection's face repacked), with the outlines the text tool reads.
    let mut readable = 0;
    for face in faces.iter() {
        let bytes = service.read(&face.id, &|| false).unwrap_or_else(|error| panic!("{} {}: {error}", face.family, face.style));
        let tag = &bytes[0..4];
        assert!(tag == [0, 1, 0, 0] || tag == b"OTTO" || tag == b"true", "{} {}: {tag:?}", face.family, face.style);
        let mut skipped = 0;
        let (collection, inspected) = styk_services::fonts::inspect_file(&mut &bytes[..], "face.ttf", 1, &|| false, &mut skipped).unwrap();
        assert!(!collection && inspected.len() == 1, "{} {}", face.family, face.style);
        readable += 1;
    }
    println!("measured: {readable} faces read back as standalone fonts");
}

#[test]
fn the_text_environment_comes_from_the_configuration() {
    let environment = AndroidTextEnvironment::shared();
    println!("measured: before the configuration arrives: scale {}, locale {:?}", environment.scale(), environment.locale());
    assert!(environment.scale() >= 1.0);
    // The NDK's configuration, as the binding fills it from the activity: density and language read back.
    // SAFETY: a configuration made, set, read and deleted here.
    let (density, language, country) = unsafe {
        let config = ndk_sys::AConfiguration_new();
        ndk_sys::AConfiguration_setDensity(config, 420);
        ndk_sys::AConfiguration_setLanguage(config, c"it".as_ptr());
        ndk_sys::AConfiguration_setCountry(config, c"IT".as_ptr());
        let read = read_configuration(config);
        ndk_sys::AConfiguration_delete(config);
        read
    };
    let tag = styk_platform::android::environment::locale_tag(language, country);
    assert_eq!((density, tag.as_str()), (420, "it-IT"));
    let before = environment.revision();
    environment.apply(density, &tag);
    environment.apply(density, &tag);
    assert_eq!(environment.revision(), before + 1);
    assert_eq!((environment.scale(), environment.locale()), (2.625, "it-IT".to_string()));
}

#[test]
fn the_platform_s_services_on_android_have_sound_fonts_and_the_environment() {
    let services = styk_platform::services(None).unwrap();
    assert!(services.audio.is_some(), "sound output");
    assert!(services.audio_decoder.is_some(), "decoder");
    assert!(services.fonts.is_some(), "fonts");
    assert!(services.text_environment.is_some(), "text environment");
}
