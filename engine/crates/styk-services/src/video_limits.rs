//! The limits of a video export request and the checks that enforce them, ported from `validateConfig`
//! (`desktop/video-export-service.cjs`) and the checks `encodeNativeVideo` (`src/native-video-export.mjs`) runs first.
//! Order matters: the first failing check names the error, as today's.

use crate::video::*;

/// A video request as typed, before it is checked: numbers are what a person or a script supplied.
#[derive(Clone, Debug, PartialEq)]
pub struct RawVideoConfig {
    pub format: String,
    /// `None`: the format's default codec.
    pub codec: Option<String>,
    pub width: f64,
    pub height: f64,
    pub fps: f64,
    pub total_frames: f64,
    /// `None`: 0.8.
    pub quality: Option<f64>,
    /// `None`: 1 GiB.
    pub max_bytes: Option<f64>,
    pub bitrate: Option<f64>,
    pub audio: bool,
}

impl RawVideoConfig {
    /// The request as the checks read it: what a service checks again before it starts its encoder.
    pub fn from_request(request: &VideoRequest) -> RawVideoConfig {
        RawVideoConfig {
            format: match request.container {
                Container::Asf => "wmv".into(),
                other => other.muxer().into(),
            },
            codec: Some(request.codec.id().into()),
            width: request.width as f64,
            height: request.height as f64,
            fps: request.fps,
            total_frames: request.total_frames as f64,
            quality: Some(request.rate.quality),
            max_bytes: Some(request.max_bytes as f64),
            bitrate: request.rate.bitrate,
            audio: request.audio,
        }
    }
}

/// Which check refused a request: the one `encodeNativeVideo` runs in the page, or the service's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Native,
    Service,
}

fn invalid(key: &str, message: String) -> VideoError {
    VideoError::Invalid { key: key.to_string(), message }
}

fn is_integer(value: f64) -> bool {
    value.is_finite() && value.trunc() == value
}

fn integer(value: f64, min: f64, max: f64, label: &str) -> Result<f64, VideoError> {
    if !is_integer(value) || value < min || value > max {
        return Err(invalid("desktop.videoExportService.errors.nameMustBeAnIntegerBetweenMinAndMax", format!("{label} must be an integer between {min} and {max}.")));
    }
    Ok(value)
}

fn finite(value: f64, min: f64, max: f64, label: &str) -> Result<f64, VideoError> {
    if !value.is_finite() || value < min || value > max {
        return Err(invalid("desktop.videoExportService.errors.nameMustBeBetweenMinAndMax", format!("{label} must be between {min} and {max}.")));
    }
    Ok(value)
}

/// The checks `encodeNativeVideo` runs before it asks the desktop for an encoder, in its order. `max_pixels` is the
/// interface's export bound (67,108,864; 16,777,216 on Safari).
pub fn check_native(raw: &RawVideoConfig, max_pixels: f64) -> Result<(), VideoError> {
    native(raw, max_pixels, &|container, codec| container.codecs().iter().any(|c| c.id() == codec))
}

/// [`check_native`] for a service that lists its own codecs: a codec named for a container must be one of its rows for
/// that container (offered or not: one that is not offered is refused by [`check_offered`] with its reason).
pub fn check_native_offered(raw: &RawVideoConfig, max_pixels: f64, offer: &Capabilities) -> Result<(), VideoError> {
    native(raw, max_pixels, &|container, codec| offer.codecs.iter().any(|c| c.container == container && c.codec.id() == codec))
}

fn native(raw: &RawVideoConfig, max_pixels: f64, listed: &dyn Fn(Container, &str) -> bool) -> Result<(), VideoError> {
    let container = Container::parse(&raw.format).ok_or_else(|| invalid("errors.nativeVideoExport.chooseWebmMp4AviOrWmvForNative", "Choose WebM, MP4, AVI or WMV for native video export.".into()))?;
    if let Some(codec) = &raw.codec
        && !listed(container, codec)
    {
        return Err(invalid("errors.nativeVideoExport.chooseASupportedCodecForThisVideoFormat", "Choose a supported codec for this video format.".into()));
    }
    let max = MAX_SIDE as f64;
    if !is_integer(raw.width) || !is_integer(raw.height) || raw.width < 1.0 || raw.height < 1.0 || raw.width > max || raw.height > max || raw.width * raw.height > max_pixels {
        return Err(invalid("errors.nativeVideoExport.nativeVideoSupportsUpToMillionPixelsPer", format!("Native video supports up to {} million pixels per frame.", (max_pixels / 1e6).round())));
    }
    if !raw.fps.is_finite() || raw.fps < 1.0 || raw.fps > 1000.0 || !is_integer(raw.total_frames) || raw.total_frames < 1.0 || raw.total_frames > MAX_FRAMES as f64 {
        return Err(invalid("errors.nativeVideoExport.chooseAValidVideoFrameRateAndFrame", "Choose a valid video frame rate and frame count.".into()));
    }
    let quality = raw.quality.unwrap_or(0.9);
    if !quality.is_finite() || !(0.0..=1.0).contains(&quality) {
        return Err(invalid("errors.nativeVideoExport.videoQualityMustBeBetweenZeroAndOne", "Video quality must be between zero and one.".into()));
    }
    if let Some(bitrate) = raw.bitrate
        && (!bitrate.is_finite() || bitrate < 1000.0 || bitrate > 200e6)
    {
        return Err(invalid("errors.nativeVideoExport.videoBitrateMustBeBetween1KbitS", "Video bitrate must be between 1 kbit/s and 200 Mbit/s.".into()));
    }
    let max_bytes = raw.max_bytes.unwrap_or(MAX_OUTPUT_BYTES as f64);
    if !is_integer(max_bytes) || max_bytes < MIN_OUTPUT_BYTES as f64 || max_bytes > MAX_OUTPUT_BYTES as f64 {
        return Err(invalid("errors.nativeVideoExport.nativeVideoSizeMustBeLimitedToBetween", "Native video size must be limited to between 1 KiB and 1 GiB.".into()));
    }
    Ok(())
}

/// `validateConfig`: the service's own checks, in its order, giving the typed request.
pub fn check_service(raw: &RawVideoConfig) -> Result<FfmpegRequest, VideoError> {
    if raw.audio && raw.total_frames / raw.fps > MAX_AUDIO_SECONDS {
        return Err(invalid("desktop.videoExportService.errors.audioVideoExportsSupportUpToOneHour", "Audio video exports support up to one hour.".into()));
    }
    let container = Container::parse(&raw.format).ok_or_else(|| invalid("desktop.videoExportService.errors.chooseWebMMP4AVIOrWMVVideo", "Choose WebM, MP4, AVI, or WMV video.".into()))?;
    let codec = match &raw.codec {
        None => container.codecs()[0],
        Some(id) => *container
            .codecs()
            .iter()
            .find(|c| c.id() == id)
            .ok_or_else(|| invalid("desktop.videoExportService.errors.chooseASupportedCodecForTheSelectedVideoFormat", "Choose a supported codec for the selected video format.".into()))?,
    };
    let width = integer(raw.width, 1.0, MAX_SIDE as f64, "Video width")?;
    let height = integer(raw.height, 1.0, MAX_SIDE as f64, "Video height")?;
    if width * height > MAX_FFMPEG_PIXELS as f64 {
        return Err(invalid("desktop.videoExportService.errors.nativeVideoExportSupportsUpTo16MillionPixelsPerFrame", "Native video export supports up to 16 million pixels per frame.".into()));
    }
    let fps = finite(raw.fps, 1.0, 1000.0, "Video frame rate")?;
    let total_frames = integer(raw.total_frames, 1.0, MAX_FRAMES as f64, "Video frame count")?;
    let quality = finite(raw.quality.unwrap_or(0.8), 0.0, 1.0, "Video quality")?;
    let max_bytes = integer(raw.max_bytes.unwrap_or(MAX_OUTPUT_BYTES as f64), MIN_OUTPUT_BYTES as f64, MAX_OUTPUT_BYTES as f64, "Video size limit")?;
    let bitrate = raw.bitrate.map(|b| finite(b, 1000.0, 200e6, "Video bitrate")).transpose()?;
    Ok(FfmpegRequest {
        container,
        codec,
        width: width as u32,
        height: height as u32,
        fps,
        total_frames: total_frames as u32,
        rate: Rate { quality, bitrate },
        max_bytes: max_bytes as u64,
        audio: raw.audio,
    })
}

/// The message of a service that cannot encode at all, when it gives none (`exportCapabilities.thisNativeVideoEncoderIsUnavailable`).
pub const UNAVAILABLE: &str = "This native video encoder is unavailable.";

/// The service's checks of a request planned against what it offers (`VideoService::capabilities`): the encoder must
/// be available and offer the format and codec (a request that names no codec gets the container's first offered one),
/// in their reasons' words when not. A codec without limits of its own is the desktop's FFmpeg and gets today's checks
/// ([`check_service`]) unchanged; one with limits (a phone's encoder) gets the same checks in the same order with the
/// encoder's numbers where they are stricter: its sizes after padding to its alignment, its most pixels, its frame
/// rates and its bitrates, in today's sentences. Last, the sound track must be one the service encodes.
pub fn check_offered(raw: &RawVideoConfig, offer: &Capabilities) -> Result<VideoRequest, VideoError> {
    if !offer.available {
        return Err(VideoError::Unavailable(offer.reason.clone().unwrap_or_else(|| UNAVAILABLE.into())));
    }
    let container = Container::parse(&raw.format).ok_or_else(|| invalid("desktop.videoExportService.errors.chooseWebMMP4AVIOrWMVVideo", "Choose WebM, MP4, AVI, or WMV video.".into()))?;
    let row = match &raw.codec {
        None => offer.default_codec(container),
        Some(id) => Codec::parse(id).and_then(|codec| offer.codec(container, codec)),
    }
    .ok_or_else(|| invalid("desktop.videoExportService.errors.chooseASupportedCodecForTheSelectedVideoFormat", "Choose a supported codec for the selected video format.".into()))?;
    if !row.supported {
        return Err(VideoError::Unavailable(row.reason.clone().unwrap_or_else(|| UNAVAILABLE.into())));
    }
    let request = match &row.limits {
        None => {
            let mut named = raw.clone();
            named.codec = Some(row.codec.id().into());
            let mut request = VideoRequest::from(check_service(&named)?);
            request.alpha = row.alpha;
            request
        }
        Some(limits) => within(raw, row, limits)?,
    };
    if request.audio
        && let Some(sound) = offer.sound(container)
        && !sound.supported
    {
        return Err(VideoError::Unavailable(sound.reason.clone().unwrap_or_else(|| format!("This encoder does not support {} audio.", sound.codec))));
    }
    Ok(request)
}

/// `validateConfig`'s checks in its order, with the encoder's limits where it has them.
fn within(raw: &RawVideoConfig, row: &CodecSupport, limits: &CodecLimits) -> Result<VideoRequest, VideoError> {
    if raw.audio && raw.total_frames / raw.fps > MAX_AUDIO_SECONDS {
        return Err(invalid("desktop.videoExportService.errors.audioVideoExportsSupportUpToOneHour", "Audio video exports support up to one hour.".into()));
    }
    let width = integer(raw.width, 1.0, MAX_SIDE as f64, "Video width")?;
    let height = integer(raw.height, 1.0, MAX_SIDE as f64, "Video height")?;
    let (encoded_width, encoded_height, _) = aligned_dimensions(width as u32, height as u32, limits.alignment);
    let side = |value: u32, (min, max): (u32, u32), label: &str| {
        if value < min || value > max {
            return Err(invalid("desktop.videoExportService.errors.nameMustBeAnIntegerBetweenMinAndMax", format!("{label} must be an integer between {} and {}.", min.max(1), max.min(MAX_SIDE))));
        }
        Ok(())
    };
    side(encoded_width, limits.widths, "Video width")?;
    side(encoded_height, limits.heights, "Video height")?;
    if let Some(max) = limits.max_pixels
        && encoded_width as u64 * encoded_height as u64 > max
    {
        return Err(invalid("errors.nativeVideoExport.nativeVideoSupportsUpToMillionPixelsPer", format!("Native video supports up to {} million pixels per frame.", (max as f64 / 1e6).round())));
    }
    let fps = finite(raw.fps, 1.0, 1000.0, "Video frame rate")?;
    finite(fps, limits.frame_rates.0.max(1.0), limits.frame_rates.1.min(1000.0), "Video frame rate")?;
    let total_frames = integer(raw.total_frames, 1.0, MAX_FRAMES as f64, "Video frame count")?;
    let quality = finite(raw.quality.unwrap_or(0.8), 0.0, 1.0, "Video quality")?;
    let max_bytes = integer(raw.max_bytes.unwrap_or(MAX_OUTPUT_BYTES as f64), MIN_OUTPUT_BYTES as f64, MAX_OUTPUT_BYTES as f64, "Video size limit")?;
    let bitrate = raw.bitrate.map(|b| finite(b, 1000.0, 200e6, "Video bitrate")).transpose()?;
    if let Some(bitrate) = bitrate {
        finite(bitrate, (limits.bitrates.0 as f64).max(1000.0), (limits.bitrates.1 as f64).min(200e6), "Video bitrate")?;
    }
    Ok(VideoRequest {
        container: row.container,
        codec: row.codec,
        width: width as u32,
        height: height as u32,
        fps,
        total_frames: total_frames as u32,
        rate: Rate { quality, bitrate },
        alpha: row.alpha,
        max_bytes: max_bytes as u64,
        audio: raw.audio,
        installed: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw() -> RawVideoConfig {
        RawVideoConfig { format: "mp4".into(), codec: None, width: 64.0, height: 36.0, fps: 24.0, total_frames: 48.0, quality: None, max_bytes: None, bitrate: None, audio: false }
    }

    #[test]
    fn a_plain_request_passes_both_checks() {
        check_native(&raw(), 67_108_864.0).unwrap();
        let request = check_service(&raw()).unwrap();
        assert_eq!((request.codec, request.rate.quality, request.max_bytes), (Codec::H264, 0.8, 1 << 30));
    }

    #[test]
    fn the_service_is_stricter_about_pixels_than_the_interface() {
        let mut big = raw();
        big.width = 5000.0;
        big.height = 5000.0;
        check_native(&big, 67_108_864.0).unwrap();
        assert!(matches!(check_service(&big), Err(VideoError::Invalid { key, .. }) if key.ends_with("UpTo16MillionPixelsPerFrame")));
    }

    #[test]
    fn sound_is_limited_to_an_hour() {
        let mut long = raw();
        long.audio = true;
        long.total_frames = 3601.0 * 24.0;
        assert!(matches!(check_service(&long), Err(VideoError::Invalid { key, .. }) if key.ends_with("SupportUpToOneHour")));
        long.audio = false;
        check_service(&long).unwrap();
    }

    /// What a mid-range phone offers: H.264 to 4096 by 2304 at up to 120 frames a second, VP8 to 1920 by 1080, no VP9,
    /// AAC sound but no Opus.
    fn phone() -> Capabilities {
        let limits = |encoder: &str, widths, heights, rates, max_pixels| CodecLimits {
            encoder: encoder.into(),
            hardware: true,
            widths,
            heights,
            alignment: (2, 2),
            max_pixels,
            frame_rates: rates,
            bitrates: (1, 40_000_000),
            bitrate_modes: BitrateModes { variable: true, constant: true, quality: false },
            color_formats: vec![21],
        };
        Capabilities {
            available: true,
            reason: None,
            version: "phone".into(),
            codecs: vec![
                CodecSupport { limits: Some(limits("c2.h264", (32, 4096), (32, 2304), (1.0, 120.0), Some(4096 * 2304))), ..CodecSupport::offered(Container::Mp4, Codec::H264) },
                CodecSupport::refused(Container::Webm, Codec::Vp9, "No WebM encoder supports these export dimensions and frame rate."),
                CodecSupport { alpha: false, limits: Some(limits("c2.vp8", (2, 1920), (2, 1080), (1.0, 60.0), None)), ..CodecSupport::offered(Container::Webm, Codec::Vp8) },
                CodecSupport::refused(Container::Avi, Codec::Mpeg4, "Available in the desktop app with its native video encoder."),
            ],
            sound: vec![
                SoundSupport { container: Container::Mp4, codec: "aac".into(), supported: true, reason: None },
                SoundSupport { container: Container::Webm, codec: "opus".into(), supported: false, reason: None },
            ],
        }
    }

    fn message(result: Result<VideoRequest, VideoError>) -> String {
        match result {
            Err(VideoError::Invalid { message, .. } | VideoError::Unavailable(message)) => message,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn an_offer_without_limits_keeps_todays_checks_and_results() {
        let offer = Capabilities { available: true, codecs: [Container::Webm, Container::Mp4, Container::Avi, Container::Asf].iter().flat_map(|c| c.codecs().iter().map(|&codec| CodecSupport::offered(*c, codec))).collect(), ..Capabilities::default() };
        let mut cases = vec![raw()];
        for format in ["webm", "mp4", "avi", "wmv"] {
            let mut r = raw();
            r.format = format.into();
            r.width = 65.0;
            r.bitrate = Some(250_000.0);
            r.audio = true;
            cases.push(r);
        }
        let mut big = raw();
        big.width = 5000.0;
        big.height = 5000.0;
        cases.push(big);
        for r in cases {
            assert_eq!(check_offered(&r, &offer).map_err(|e| e.to_string()), check_service(&r).map(VideoRequest::from).map_err(|e| e.to_string()), "{r:?}");
        }
    }

    #[test]
    fn what_the_service_does_not_offer_is_refused_with_its_reason() {
        let mut r = raw();
        r.format = "avi".into();
        assert_eq!(message(check_offered(&r, &phone())), "Available in the desktop app with its native video encoder.");
        r.format = "wmv".into();
        assert!(matches!(check_offered(&r, &phone()), Err(VideoError::Invalid { key, .. }) if key.ends_with("chooseASupportedCodecForTheSelectedVideoFormat")));
        r.format = "webm".into();
        r.codec = Some("vp9".into());
        assert_eq!(message(check_offered(&r, &phone())), "No WebM encoder supports these export dimensions and frame rate.");
        let unavailable = Capabilities { available: false, reason: Some("No encoder here.".into()), ..phone() };
        assert_eq!(message(check_offered(&raw(), &unavailable)), "No encoder here.");
        let silent = Capabilities { available: false, ..phone() };
        assert_eq!(message(check_offered(&raw(), &silent)), UNAVAILABLE);
    }

    #[test]
    fn a_container_without_a_codec_named_gets_its_first_offered_codec_and_its_alpha() {
        let mut r = raw();
        r.format = "webm".into();
        let request = check_offered(&r, &phone()).unwrap();
        assert_eq!((request.codec, request.alpha), (Codec::Vp8, false));
        let request = check_offered(&raw(), &phone()).unwrap();
        assert_eq!((request.container, request.codec, request.alpha, request.rate.quality), (Container::Mp4, Codec::H264, false, 0.8));
    }

    #[test]
    fn the_encoders_limits_refuse_in_todays_sentences() {
        let refuse = |edit: &dyn Fn(&mut RawVideoConfig)| {
            let mut r = raw();
            edit(&mut r);
            message(check_offered(&r, &phone()))
        };
        assert_eq!(refuse(&|r| r.width = 4097.0), "Video width must be an integer between 32 and 4096.");
        assert_eq!(refuse(&|r| r.height = 30.0), "Video height must be an integer between 32 and 2304.");
        assert_eq!(refuse(&|r| r.fps = 121.0), "Video frame rate must be between 1 and 120.");
        assert_eq!(refuse(&|r| r.bitrate = Some(50e6)), "Video bitrate must be between 1000 and 40000000.");
        assert_eq!(refuse(&|r| r.width = 0.0), "Video width must be an integer between 1 and 16384.", "today's check first");
        assert_eq!(refuse(&|r| { r.format = "webm".into(); r.width = 1919.0; r.height = 1081.0; }), "Video height must be an integer between 2 and 1080.", "padding counts");
        let tight = Capabilities { codecs: vec![CodecSupport { limits: Some(CodecLimits { max_pixels: Some(2_000_000), ..phone().codecs[0].limits.clone().unwrap() }), ..phone().codecs[0].clone() }], ..phone() };
        let mut r = raw();
        r.width = 1920.0;
        r.height = 1080.0;
        assert_eq!(message(check_offered(&r, &tight)), "Native video supports up to 2 million pixels per frame.");
        r.width = 1919.0;
        r.height = 1039.0;
        assert_eq!(check_offered(&r, &tight).unwrap().width, 1919, "odd sizes are padded, not refused");
    }

    #[test]
    fn sound_the_service_cannot_encode_is_refused_and_sound_it_can_passes() {
        let mut r = raw();
        r.audio = true;
        assert!(check_offered(&r, &phone()).unwrap().audio);
        r.format = "webm".into();
        assert_eq!(message(check_offered(&r, &phone())), "This encoder does not support opus audio.");
        r.audio = false;
        check_offered(&r, &phone()).unwrap();
    }

    #[test]
    fn the_native_check_reads_the_codecs_a_service_lists() {
        let mut r = raw();
        r.format = "webm".into();
        r.codec = Some("vp8".into());
        assert!(check_native(&r, 67_108_864.0).is_err(), "the desktop's WebM has VP9 only");
        check_native_offered(&r, 67_108_864.0, &phone()).unwrap();
        r.codec = Some("h264".into());
        assert!(matches!(check_native_offered(&r, 67_108_864.0, &phone()), Err(VideoError::Invalid { key, .. }) if key.ends_with("chooseASupportedCodecForThisVideoFormat")));
    }

    #[test]
    fn each_limit_refuses_the_value_just_outside_it() {
        let edits: Vec<Box<dyn Fn(&mut RawVideoConfig)>> = vec![
            Box::new(|r| r.width = 0.0),
            Box::new(|r| r.width = 16385.0),
            Box::new(|r| r.height = 1.5),
            Box::new(|r| r.fps = 0.5),
            Box::new(|r| r.fps = 1001.0),
            Box::new(|r| r.total_frames = 0.0),
            Box::new(|r| r.total_frames = 1_000_001.0),
            Box::new(|r| r.quality = Some(1.1)),
            Box::new(|r| r.bitrate = Some(999.0)),
            Box::new(|r| r.bitrate = Some(2e8 + 1.0)),
            Box::new(|r| r.max_bytes = Some(1023.0)),
            Box::new(|r| r.max_bytes = Some((1u64 << 30) as f64 + 1.0)),
        ];
        for edit in edits {
            let mut r = raw();
            edit(&mut r);
            assert!(check_native(&r, 67_108_864.0).is_err());
            assert!(check_service(&r).is_err());
        }
    }
}
