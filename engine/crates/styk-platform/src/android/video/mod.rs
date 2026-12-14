//! Video export on the phone: MP4 with H.264 and an AAC sound track, and WebM with VP9 or VP8 (and Opus sound) where
//! the phone encodes them, through the NDK's media codecs and muxer, behind the [`styk_services::video`] traits.
//! `docs/native/video-export.md`, "Android".
//!
//! - [`codecs`]: what this phone's encoders can do, asked at run time (the codec store on Android 16 and later,
//!   configuring the encoders before), never assumed.
//! - [`session`]: one export on an encoder thread; frames converted to the encoder's YUV ([`crate::video::yuv`]),
//!   timed from their index, one in flight, cancellable within a 10 ms wait.
//! - [`media`]: owned handles over the NDK's codec, format, muxer and extractor.
//! - [`inspect`]: reads a finished file back (tracks, samples, durations), for the tests and for diagnostics.
//!
//! The file is written in the job's stage beside the destination ([`crate::video::staging`], the desktop's) and renamed
//! over it only when it is complete, so a cancelled or failed export leaves nothing where a person would find it. A
//! destination in the gallery or another app is the export destination's (`styk_services::share`): it copies a finished
//! file, it never receives a half one.

pub mod codecs;
pub mod inspect;
pub mod media;
mod session;

use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Mutex;

use styk_services::video::{
    aligned_dimensions, js_round, rate_target, Capabilities, Codec, CodecSupport, Committed, Container, FrameLayout, SoundSupport, VideoError, VideoRequest, VideoService, VideoSession,
};
use styk_services::video_limits::{check_offered, RawVideoConfig, UNAVAILABLE};
use styk_services::Cancel;

use crate::video::staging::{self, Stage};
use crate::video::yuv::{Layout, Matrix, Planes};
use media::{key, Codec as MediaCodec};
use session::{audio_format, Encoders, Session};

/// The video codecs a phone may offer, in the order they are preferred (a container's default is its first offered).
const VIDEO: [(Container, Codec); 3] = [(Container::Mp4, Codec::H264), (Container::Webm, Codec::Vp9), (Container::Webm, Codec::Vp8)];
/// The formats only the desktop's encoders make.
const DESKTOP: [(Container, Codec); 5] = [(Container::Mp4, Codec::Mpeg4), (Container::Avi, Codec::Mpeg4), (Container::Avi, Codec::Ffv1), (Container::Avi, Codec::Rawvideo), (Container::Asf, Codec::Wmv2)];
/// Today's reason for a format a build without the desktop's encoder cannot make (`exportCapabilities.availableInTheDesktopAppWithItsNative`).
const DESKTOP_ONLY: &str = "Available in the desktop app with its native video encoder.";

/// The name a codec has in messages.
fn label(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "H.264",
        Codec::Vp8 => "VP8",
        Codec::Vp9 => "VP9",
        other => other.id(),
    }
}

/// The phone's media codecs as a [`VideoService`]. What they offer is asked once, on the first call that needs it (a
/// worker's: it creates and configures encoders), and kept.
#[derive(Default)]
pub struct MediaCodecVideoService {
    probed: Mutex<Option<Capabilities>>,
}

impl MediaCodecVideoService {
    pub fn new() -> MediaCodecVideoService {
        MediaCodecVideoService::default()
    }

    fn probe(&self) -> Capabilities {
        let mut probed = self.probed.lock().unwrap_or_else(|e| e.into_inner());
        probed.get_or_insert_with(discover).clone()
    }
}

/// What this phone's encoders offer, asked now.
pub fn discover() -> Capabilities {
    let mut codecs: Vec<CodecSupport> = VIDEO
        .into_iter()
        .map(|(container, codec)| match codecs::find(codec.media_type().expect("a phone's codec has a media type")) {
            Ok(found) => CodecSupport { container, codec, supported: true, reason: None, alpha: false, limits: Some(found.limits) },
            Err(_) => CodecSupport::refused(container, codec, UNAVAILABLE),
        })
        .collect();
    codecs.extend(DESKTOP.into_iter().map(|(container, codec)| CodecSupport::refused(container, codec, DESKTOP_ONLY)));
    let sound = [(Container::Mp4, "aac", "audio/mp4a-latm"), (Container::Webm, "opus", "audio/opus")]
        .into_iter()
        .map(|(container, codec, media_type)| {
            let supported = codecs::audio(media_type);
            SoundSupport { container, codec: codec.into(), supported, reason: None }
        })
        .chain([Container::Avi, Container::Asf].into_iter().map(|container| SoundSupport { container, codec: container.audio_codec().into(), supported: false, reason: Some(DESKTOP_ONLY.into()) }))
        .collect();
    let available = codecs.iter().any(|c| c.supported);
    Capabilities {
        available,
        reason: (!available).then(|| UNAVAILABLE.into()),
        version: format!("{}; {}", codecs::device(), if codecs::store() { "the codec store" } else { "configured encoders" }),
        codecs,
        sound,
    }
}

impl VideoService for MediaCodecVideoService {
    fn capabilities(&self) -> Capabilities {
        self.probe()
    }

    fn begin(&self, destination: &Path, request: &VideoRequest, cancel: &Cancel) -> Result<Box<dyn VideoSession>, VideoError> {
        if request.installed.is_some() {
            return Err(VideoError::Unavailable("Installed Video for Windows codecs are available only in the Windows desktop app.".into()));
        }
        if request.alpha {
            return Err(VideoError::Unavailable("The phone's video encoders do not keep transparency.".into()));
        }
        // The plan's checks again, against what this phone offers: a request planned elsewhere is refused here, in the
        // same words, before anything is made.
        let capabilities = self.probe();
        check_offered(&RawVideoConfig::from_request(request), &capabilities)?;
        let limits = capabilities.codec(request.container, request.codec).and_then(|row| row.limits.clone()).ok_or_else(|| VideoError::Unavailable(UNAVAILABLE.into()))?;
        let (width, height, fps) = (request.width, request.height, request.fps);
        let (encoded_width, encoded_height, edge) = aligned_dimensions(width, height, limits.alignment);
        let refused_size = || VideoError::Unavailable(format!("This phone cannot encode {} at these dimensions and frame rate.", label(request.codec)));
        if codecs::takes(&limits.encoder, encoded_width, encoded_height, fps) == Some(false) {
            return Err(refused_size());
        }
        // The destination before the encoder: a folder that cannot be written is refused first, as on the desktop.
        let stage = Stage::create(destination)?;
        let matrix = Matrix::for_size(encoded_width, encoded_height);
        let bitrate = request.rate.bitrate.map_or_else(|| rate_target(width, height, fps, request.rate.quality), |typed| js_round(typed) as u64).clamp(limits.bitrates.0, limits.bitrates.1);
        let mode = if limits.bitrate_modes.variable {
            Some(media::BITRATE_MODE_VBR)
        } else if limits.bitrate_modes.constant {
            Some(media::BITRATE_MODE_CBR)
        } else {
            None
        };
        let media_type = request.codec.media_type().ok_or_else(|| VideoError::Unavailable(DESKTOP_ONLY.into()))?;
        let mut configured = None;
        for &color in &limits.color_formats {
            let Some(mut codec) = codecs::open_video(&limits.encoder, media_type) else { continue };
            let mut format = codecs::video_format(media_type, encoded_width, encoded_height, color, fps, bitrate, mode);
            // The colour description the frames are converted with, written into the stream.
            let standard = match matrix {
                Matrix::Bt709 => media::COLOR_STANDARD_BT709,
                Matrix::Bt601 if encoded_height.min(encoded_width) > 480 => media::COLOR_STANDARD_BT601_PAL,
                Matrix::Bt601 => media::COLOR_STANDARD_BT601_NTSC,
            };
            format.set_i32(key::COLOR_STANDARD, standard);
            format.set_i32(key::COLOR_RANGE, media::COLOR_RANGE_LIMITED);
            format.set_i32(key::COLOR_TRANSFER, media::COLOR_TRANSFER_SDR_VIDEO);
            // Not real time: an export may take the time it needs.
            format.set_i32(key::PRIORITY, 1);
            if codec.configure_encoder(&format).is_ok() {
                configured = Some((codec, color));
                break;
            }
        }
        let (mut video, color) = configured.ok_or_else(refused_size)?;
        let input = video.input_format();
        let layout_of = input.as_ref().and_then(|f| f.i32(key::COLOR_FORMAT)).and_then(Layout::of).or_else(|| Layout::of(color));
        let layout = layout_of.ok_or_else(|| VideoError::Unavailable(format!("The phone's {} encoder takes no colour format this app writes.", label(request.codec))))?;
        let stride = input.as_ref().and_then(|f| f.i32(key::STRIDE)).filter(|&s| s >= encoded_width as i32).map_or(encoded_width as usize, |s| s as usize);
        let slice_height = input.as_ref().and_then(|f| f.i32(key::SLICE_HEIGHT)).filter(|&s| s >= encoded_height as i32).map_or(encoded_height as usize, |s| s as usize);
        let planes = Planes { layout, width: encoded_width, height: encoded_height, stride, slice_height };
        video.start().map_err(VideoError::Encoder)?;
        let mut legacy_google_aac = false;
        let audio = if request.audio {
            let sound = capabilities.sound(request.container).map_or_else(|| request.container.audio_codec().to_string(), |s| s.codec.clone());
            let refused = || VideoError::Unavailable(format!("This encoder does not support {sound} audio."));
            let format = audio_format(request.container).ok_or_else(refused)?;
            // Android 8's Google AAC codec reports neither its name nor its
            // encoder delay. Select that known component explicitly only on
            // those devices. Never apply the extra drain to a vendor codec.
            let legacy = if request.container == Container::Mp4 && media::AMediaCodec_getName().is_none() {
                MediaCodec::by_name("OMX.google.aac.encoder").and_then(|mut codec| {
                    codec.configure_encoder(&format).ok()?;
                    codec.start().ok()?;
                    Some(codec)
                })
            } else {
                None
            };
            if let Some(codec) = legacy {
                legacy_google_aac = true;
                Some(codec)
            } else {
                let mut codec = MediaCodec::encoder_for(&format.string(key::MIME).unwrap_or_default()).ok_or_else(refused)?;
                codec.configure_encoder(&format).map_err(|_| refused())?;
                codec.start().map_err(VideoError::Encoder)?;
                Some(codec)
            }
        } else {
            None
        };
        let webm = request.container == Container::Webm;
        let output = stage.path(if webm { "video.webm" } else { "video.mp4" });
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(&output).map_err(|e| VideoError::Destination { path: output.clone(), message: e.to_string() })?;
        let frame = FrameLayout { width, height, bytes: width as usize * height as usize * 4, matte: true, legacy_canvas: false, encoded: (encoded_width, encoded_height), edge };
        let session = Session::start(request, frame, Encoders { video, planes, matrix, audio, legacy_google_aac, output: file, webm }, stage, output, destination, cancel)?;
        Ok(Box::new(session))
    }

    fn retry_commit(&self, artifact: &Path, destination: &Path) -> Result<Committed, VideoError> {
        staging::commit_kept(artifact, destination)
    }
}
