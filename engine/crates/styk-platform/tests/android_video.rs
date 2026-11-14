//! Video export on a real phone: what its encoders offer, MP4 and WebM files made from generated frames and read back
//! with the phone's own extractor, a cancel and a failure leaving nothing behind. Built for the device and run there by
//! `node scripts/android.mjs native-test -p styk-platform --test android_video --serial ID` (`docs/ANDROID.md`,
//! "Platform services"); elsewhere it is empty.
//!
//! The exports are written under the test's own folder in `/data/local/tmp` and removed. The tests print what they
//! measured (`measured: …` lines) for the record; what they assert is stated beside each. They run one at a time
//! (`--test-threads=1` is not needed: they share no state, but a phone has few encoder instances, so each test holds a
//! lock while it encodes).

#![cfg(target_os = "android")]

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use styk_platform::android::video::{codecs, discover, inspect::inspect, MediaCodecVideoService};
use styk_services::video::{Codec, Container, Rate, VideoError, VideoRequest, VideoService, AUDIO_RATE};
use styk_services::Cancel;

/// One export at a time: a phone has a handful of encoder instances, and the timings mean more alone.
static ENCODER: Mutex<()> = Mutex::new(());

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("styk-video-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Everything in `dir`, sorted.
fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

fn request(container: Container, codec: Codec, width: u32, height: u32, fps: f64, frames: u32, audio: bool) -> VideoRequest {
    VideoRequest { alpha: false, audio, ..VideoRequest::new(container, codec, width, height, fps, frames, Rate { quality: 0.8, bitrate: None }) }
}

/// A frame of moving colour bars with a square that walks across, so that every frame differs.
fn draw(index: u32, width: u32, height: u32, out: &mut Vec<u8>) {
    out.clear();
    let square = (index * 8) % width.max(1);
    for y in 0..height {
        for x in 0..width {
            let bar = (x * 8 / width.max(1)) as u8;
            let inside = x >= square && x < square + height / 4 && y >= height / 3 && y < height / 3 + height / 4;
            let pixel = if inside { [255, 255, 255, 255] } else { [bar * 32, 255 - bar * 32, ((index * 3) % 256) as u8, 255] };
            out.extend_from_slice(&pixel);
        }
    }
}

/// A quiet 440 Hz tone, the whole mix, in 250 ms chunks as the core's offline mixer gives it.
fn tone(frames: u32, fps: f64) -> Vec<Vec<f32>> {
    let pairs = (styk_services::video::audio_bytes(frames, fps) / 8) as usize;
    let chunk = AUDIO_RATE as usize / 4;
    let mut chunks = Vec::new();
    let mut at = 0;
    while at < pairs {
        let count = chunk.min(pairs - at);
        chunks.push((at..at + count).flat_map(|i| {
            let value = 0.01 * (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / AUDIO_RATE as f32).sin();
            [value, value]
        }).collect());
        at += count;
    }
    chunks
}

/// Exports `request` to `destination`; returns the seconds it took.
fn export(service: &MediaCodecVideoService, destination: &Path, request: &VideoRequest) -> Result<f64, VideoError> {
    let started = Instant::now();
    let cancel = Cancel::new();
    let mut session = service.begin(destination, request, &cancel)?;
    if request.audio {
        for chunk in tone(request.total_frames, request.fps) {
            session.write_audio(&chunk)?;
        }
    }
    let (width, height) = (request.width, request.height);
    for index in 0..request.total_frames {
        let mut buffer = session.acquire()?;
        draw(index, width, height, buffer.bytes_mut());
        session.submit(buffer)?;
    }
    session.finish()?;
    Ok(started.elapsed().as_secs_f64())
}

#[test]
fn the_phone_reports_its_encoders_and_their_limits() {
    let _one = ENCODER.lock().unwrap();
    let started = Instant::now();
    let capabilities = discover();
    println!("measured: capabilities asked in {:.0} ms on {}", started.elapsed().as_secs_f64() * 1000.0, capabilities.version);
    for row in &capabilities.codecs {
        match &row.limits {
            Some(l) => println!(
                "measured: {:?} {:?}: {} ({}), widths {:?}, heights {:?}, alignment {:?}, most pixels {:?}, frame rates {:?}, bitrates {:?}, modes {:?}, colour formats {:?}",
                row.container, row.codec, l.encoder, if l.hardware { "hardware" } else { "software" }, l.widths, l.heights, l.alignment, l.max_pixels, l.frame_rates, l.bitrates, l.bitrate_modes, l.color_formats
            ),
            None => println!("measured: {:?} {:?}: not offered ({})", row.container, row.codec, row.reason.as_deref().unwrap_or("")),
        }
    }
    for sound in &capabilities.sound {
        println!("measured: sound in {:?}: {} {}", sound.container, sound.codec, if sound.supported { "offered" } else { "not offered" });
    }
    // Every phone since Android 5 encodes H.264 and AAC (the compatibility definition requires both).
    let h264 = capabilities.codec(Container::Mp4, Codec::H264).expect("an H.264 row");
    assert!(h264.supported, "{h264:?}");
    assert!(capabilities.sound(Container::Mp4).is_some_and(|s| s.supported));
    assert!(!h264.limits.as_ref().unwrap().color_formats.is_empty(), "found by configuring the encoder");
    for (codec, media_type) in [(Codec::H264, "video/avc"), (Codec::Vp8, "video/x-vnd.on2.vp8"), (Codec::Vp9, "video/x-vnd.on2.vp9")] {
        println!("measured: {codec:?}: {:?}", codecs::find(media_type).map(|found| (found.limits.encoder, found.from_store)));
    }
}

/// The MP4 a two-second export at `width` by `height` makes, read back: 60 frames, two seconds, a sound track.
fn two_seconds_of_mp4(width: u32, height: u32) {
    let _one = ENCODER.lock().unwrap();
    let dir = folder(&format!("mp4-{width}x{height}"));
    let destination = dir.join("Two seconds.mp4");
    let service = MediaCodecVideoService::new();
    service.capabilities();
    let request = request(Container::Mp4, Codec::H264, width, height, 30.0, 60, true);
    let seconds = export(&service, &destination, &request).unwrap();
    let bytes = std::fs::metadata(&destination).unwrap().len();
    let tracks = inspect(&destination).unwrap();
    println!("measured: {width}x{height} 30 fps, 60 frames with sound: {seconds:.2} s ({:.1} frames a second), {bytes} bytes", 60.0 / seconds);
    for track in &tracks {
        println!("measured:   {} samples {} key frames {} first {:?} last {:?} duration {:?} µs, {}", track.media_type, track.samples, track.key_frames, track.first_us, track.last_us, track.duration_us, track.format);
    }
    let video = tracks.iter().find(|t| t.is_video()).expect("a video track");
    assert_eq!(video.media_type, "video/avc");
    assert_eq!(video.samples, 60, "every frame, once");
    assert_eq!((video.width, video.height), (Some(width as i32), Some(height as i32)));
    // Frame i at round(i × 10⁶ / 30) µs: the last at 1,966,667; the container's duration covers the last frame too.
    assert_eq!(video.first_us, Some(0));
    assert_eq!(video.last_us, Some(1_966_667));
    let duration = video.duration_us.expect("a duration");
    assert!((1_966_667..=2_000_001).contains(&duration), "duration {duration}");
    let audio = tracks.iter().find(|t| t.is_audio()).expect("a sound track");
    assert_eq!((audio.media_type.as_str(), audio.sample_rate, audio.channels), ("audio/mp4a-latm", Some(48_000), Some(2)));
    // 96,000 sample pairs in AAC frames of 1,024: 94 frames (the last one padded), some 2 s.
    assert!((93..=96).contains(&audio.samples), "{} AAC frames", audio.samples);
    let audio_duration = audio.duration_us.expect("a duration");
    assert!((1_950_000..=2_050_000).contains(&audio_duration), "sound of {audio_duration} µs");
    assert_eq!(listing(&dir), ["Two seconds.mp4"], "nothing but the video");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_seconds_at_1280_by_720_read_back_whole() {
    two_seconds_of_mp4(1280, 720);
}

#[test]
fn two_seconds_at_1920_by_1080_read_back_whole() {
    two_seconds_of_mp4(1920, 1080);
}

#[test]
fn an_odd_size_is_padded_by_one_black_pixel_as_on_the_desktop() {
    let _one = ENCODER.lock().unwrap();
    let dir = folder("odd");
    let destination = dir.join("odd.mp4");
    let service = MediaCodecVideoService::new();
    let request = request(Container::Mp4, Codec::H264, 641, 361, 24.0, 12, false);
    let session = service.begin(&destination, &request, &Cancel::new()).unwrap();
    let layout = session.layout().clone();
    session.abort();
    assert_eq!((layout.encoded, layout.edge), ((642, 362), Some(styk_services::video::Edge::Both)));
    export(&service, &destination, &request).unwrap();
    let tracks = inspect(&destination).unwrap();
    let video = tracks.iter().find(|t| t.is_video()).unwrap();
    assert_eq!((video.width, video.height, video.samples), (Some(642), Some(362), 12));
    assert!(tracks.iter().all(|t| !t.is_audio()), "no sound was asked for");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn webm_is_made_with_the_codec_the_phone_offers() {
    let _one = ENCODER.lock().unwrap();
    let service = MediaCodecVideoService::new();
    let capabilities = service.capabilities();
    let dir = folder("webm");
    for codec in [Codec::Vp9, Codec::Vp8] {
        let row = capabilities.codec(Container::Webm, codec).unwrap();
        let destination = dir.join(format!("{}.webm", codec.id()));
        let sound = capabilities.sound(Container::Webm).is_some_and(|s| s.supported);
        let request = request(Container::Webm, codec, 640, 360, 30.0, 30, sound);
        match export(&service, &destination, &request) {
            Ok(seconds) => {
                assert!(row.supported, "{codec:?} exported although not offered");
                let tracks = inspect(&destination).unwrap();
                let video = tracks.iter().find(|t| t.is_video()).unwrap();
                println!("measured: WebM {codec:?} 640x360, 30 frames{}: {seconds:.2} s, tracks {:?}", if sound { " with Opus" } else { "" }, tracks.iter().map(|t| (&t.media_type, t.samples)).collect::<Vec<_>>());
                assert_eq!(video.samples, 30);
                assert_eq!(tracks.iter().any(|t| t.media_type == "audio/opus"), sound);
            }
            Err(error) => {
                println!("measured: WebM {codec:?}: refused: {error}");
                assert!(!row.supported, "{codec:?} is offered but failed: {error}");
                assert_eq!(error.to_string(), row.reason.clone().unwrap(), "refused with the reason it gives");
                assert!(!destination.exists());
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_cancelled_export_leaves_nothing_and_the_existing_file_untouched() {
    let _one = ENCODER.lock().unwrap();
    let dir = folder("cancel");
    let destination = dir.join("kept.mp4");
    std::fs::write(&destination, b"the file that was there").unwrap();
    let service = MediaCodecVideoService::new();
    let request = request(Container::Mp4, Codec::H264, 1280, 720, 30.0, 300, true);
    let cancel = Cancel::new();
    let mut session = service.begin(&destination, &request, &cancel).unwrap();
    for chunk in tone(request.total_frames, request.fps) {
        session.write_audio(&chunk).unwrap();
    }
    for index in 0..20 {
        let mut buffer = session.acquire().unwrap();
        draw(index, 1280, 720, buffer.bytes_mut());
        session.submit(buffer).unwrap();
    }
    let asked = Instant::now();
    cancel.cancel();
    let refused = session.acquire().err();
    session.abort();
    println!("measured: a cancel after 20 of 300 frames at 1280x720: the session ended in {:.1} ms", asked.elapsed().as_secs_f64() * 1000.0);
    assert_eq!(refused, Some(VideoError::Cancelled));
    assert_eq!(listing(&dir), ["kept.mp4"], "no stage, no half file");
    assert_eq!(std::fs::read(&destination).unwrap(), b"the file that was there");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_finish_before_every_frame_fails_and_leaves_nothing() {
    let _one = ENCODER.lock().unwrap();
    let dir = folder("short");
    let destination = dir.join("short.mp4");
    let service = MediaCodecVideoService::new();
    let request = request(Container::Mp4, Codec::H264, 320, 240, 30.0, 10, false);
    let mut session = service.begin(&destination, &request, &Cancel::new()).unwrap();
    for index in 0..4 {
        let mut buffer = session.acquire().unwrap();
        draw(index, 320, 240, buffer.bytes_mut());
        session.submit(buffer).unwrap();
    }
    let error = session.finish().unwrap_err();
    assert_eq!(error, VideoError::Io("Send every video frame before finishing the export.".into()));
    assert!(listing(&dir).is_empty(), "{:?}", listing(&dir));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_the_phone_cannot_make_is_refused_before_anything_is_made() {
    let service = MediaCodecVideoService::new();
    let dir = folder("refused");
    let destination = dir.join("x.avi");
    let avi = request(Container::Avi, Codec::Mpeg4, 320, 240, 30.0, 10, false);
    let error = service.begin(&destination, &avi, &Cancel::new()).err().unwrap();
    assert_eq!(error, VideoError::Unavailable("Available in the desktop app with its native video encoder.".into()));
    let mut transparent = request(Container::Webm, Codec::Vp9, 320, 240, 30.0, 10, false);
    transparent.alpha = true;
    assert!(matches!(service.begin(&dir.join("x.webm"), &transparent, &Cancel::new()).err(), Some(VideoError::Unavailable(_))));
    let huge = request(Container::Mp4, Codec::H264, 16_000, 16_000, 30.0, 10, false);
    assert!(service.begin(&dir.join("x.mp4"), &huge, &Cancel::new()).is_err());
    assert!(listing(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}
