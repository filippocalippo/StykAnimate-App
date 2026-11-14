//! Video export, as a service.
//!
//! The types an export exchanges with the encoder (a request, the frame layout, progress, errors), the two traits that
//! hide the encoder (`VideoService`, `VideoSession`) and a fake for tests. No OS code: `styk-platform::video` runs the
//! bundled FFmpeg and the Video for Windows helper behind these traits on Windows, `styk-platform::android::video` the
//! phone's media codecs on Android. See `docs/native/video-export.md`.
//!
//! A [`VideoRequest`] says what to make in terms every platform reads (container, codec, size, frame rate, rate, alpha,
//! sound); each service derives what its encoder needs from it ([`FfmpegRequest::from_request`],
//! [`VfwRequest::from_request`] on Windows). What a service can make is its [`Capabilities`]: the export offers those and
//! refuses the rest with their reasons (`video_limits::check_offered`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use crate::cancel::Cancel;

/// The largest output side and the most pixels a frame may have for FFmpeg video (`validateConfig`).
pub const MAX_SIDE: u32 = 16_384;
pub const MAX_FFMPEG_PIXELS: u64 = 16 * 1024 * 1024;
/// The most pixels of a frame the VFW helper takes (the interface's export limit).
pub const MAX_VFW_PIXELS: u64 = 67_108_864;
pub const MAX_FRAMES: u32 = 1_000_000;
pub const MAX_OUTPUT_BYTES: u64 = 1 << 30;
pub const MIN_OUTPUT_BYTES: u64 = 1024;
/// A sound track the export mixes: 48 kHz stereo f32, at most one hour.
pub const AUDIO_RATE: u32 = 48_000;
pub const MAX_AUDIO_SECONDS: f64 = 3600.0;
pub const VFW_MAX_FRAME_BYTES: u64 = 64 << 20;
pub const VFW_MAX_OUTPUT_BYTES: u64 = 256 << 20;

/// JavaScript's `Math.round` on a finite number (halves go up).
pub fn js_round(value: f64) -> f64 {
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
}

/// The bytes of the sound track an export of `frames` at `fps` carries (`round(frames / fps * 48000)` stereo f32 pairs).
pub fn audio_bytes(frames: u32, fps: f64) -> u64 {
    js_round(frames as f64 / fps * AUDIO_RATE as f64) as u64 * 8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Webm,
    Mp4,
    Avi,
    /// `.wmv`
    Asf,
}

impl Container {
    pub fn muxer(self) -> &'static str {
        match self {
            Container::Webm => "webm",
            Container::Mp4 => "mp4",
            Container::Avi => "avi",
            Container::Asf => "asf",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Container::Asf => "wmv",
            other => other.muxer(),
        }
    }

    /// The codec the sound track gets in this container.
    pub fn audio_codec(self) -> &'static str {
        match self {
            Container::Mp4 => "aac",
            Container::Webm => "libopus",
            Container::Avi => "pcm_s16le",
            Container::Asf => "wmav2",
        }
    }

    /// The interface's format id.
    pub fn parse(id: &str) -> Option<Container> {
        match id {
            "webm" => Some(Container::Webm),
            "mp4" => Some(Container::Mp4),
            "avi" => Some(Container::Avi),
            "wmv" => Some(Container::Asf),
            _ => None,
        }
    }

    /// The codecs the desktop's FFmpeg offers in the container, the default first (`videoExportArguments`). Another
    /// service lists its own in its [`Capabilities`].
    pub fn codecs(self) -> &'static [Codec] {
        match self {
            Container::Webm => &[Codec::Vp9],
            Container::Mp4 => &[Codec::H264, Codec::Mpeg4],
            Container::Avi => &[Codec::Mpeg4, Codec::Ffv1, Codec::Rawvideo],
            Container::Asf => &[Codec::Wmv2],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    Vp9,
    H264,
    Mpeg4,
    Wmv2,
    Ffv1,
    Rawvideo,
    /// WebM's other codec, where a phone encodes VP8 but not VP9. The desktop's FFmpeg does not offer it.
    Vp8,
}

impl Codec {
    pub fn id(self) -> &'static str {
        match self {
            Codec::Vp9 => "vp9",
            Codec::H264 => "h264",
            Codec::Mpeg4 => "mpeg4",
            Codec::Wmv2 => "wmv2",
            Codec::Ffv1 => "ffv1",
            Codec::Rawvideo => "rawvideo",
            Codec::Vp8 => "vp8",
        }
    }

    pub fn parse(id: &str) -> Option<Codec> {
        [Codec::Vp9, Codec::H264, Codec::Mpeg4, Codec::Wmv2, Codec::Ffv1, Codec::Rawvideo, Codec::Vp8].into_iter().find(|c| c.id() == id)
    }

    /// FFmpeg's encoder name.
    pub fn encoder(self) -> &'static str {
        match self {
            Codec::Vp9 => "libvpx-vp9",
            Codec::H264 => "libx264",
            Codec::Mpeg4 => "mpeg4",
            Codec::Wmv2 => "wmv2",
            Codec::Ffv1 => "ffv1",
            Codec::Rawvideo => "rawvideo",
            Codec::Vp8 => "libvpx",
        }
    }

    /// FFmpeg's pixel format for the codec.
    pub fn pixel_format(self) -> &'static str {
        match self {
            Codec::Vp9 => "yuva420p",
            Codec::H264 | Codec::Mpeg4 | Codec::Wmv2 | Codec::Vp8 => "yuv420p",
            Codec::Ffv1 => "bgr0",
            Codec::Rawvideo => "bgr24",
        }
    }

    /// The media type a platform media framework names the codec by (Android's `MediaFormat.MIMETYPE_VIDEO_*`), for the
    /// codecs a phone may encode.
    pub fn media_type(self) -> Option<&'static str> {
        match self {
            Codec::H264 => Some("video/avc"),
            Codec::Vp8 => Some("video/x-vnd.on2.vp8"),
            Codec::Vp9 => Some("video/x-vnd.on2.vp9"),
            Codec::Mpeg4 => Some("video/mp4v-es"),
            Codec::Wmv2 | Codec::Ffv1 | Codec::Rawvideo => None,
        }
    }

    /// FFmpeg keeps the alpha plane of this codec (the engine's straight RGBA goes in; every other codec gets the black
    /// matte). A request says for itself whether its frames keep alpha ([`VideoRequest::alpha`]).
    pub fn alpha(self) -> bool {
        self == Codec::Vp9
    }

    /// Takes a quality or a bitrate (the lossless ones take neither).
    pub fn quality(self) -> bool {
        !matches!(self, Codec::Ffv1 | Codec::Rawvideo)
    }

    /// Odd sizes are padded by a black pixel only for `yuv420p` codecs.
    pub fn pads(self) -> bool {
        self.pixel_format() == "yuv420p"
    }
}

/// Which edge a padded size added a black pixel to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Right,
    Bottom,
    Both,
}

impl Edge {
    pub fn message(self, width: u32, height: u32) -> String {
        let edge = match self {
            Edge::Both => "right and bottom",
            Edge::Right => "right",
            Edge::Bottom => "bottom",
        };
        format!("Video will include a one-pixel black edge on the {edge} ({width}\u{d7}{height}).")
    }
}

/// The size a codec encodes `width` by `height` at, and the edge it pads (`codecDimensions`).
pub fn codec_dimensions(codec: Codec, width: u32, height: u32) -> (u32, u32, Option<Edge>) {
    let (right, bottom) = (codec.pads() && width % 2 == 1, codec.pads() && height % 2 == 1);
    let edge = match (right, bottom) {
        (true, true) => Some(Edge::Both),
        (true, false) => Some(Edge::Right),
        (false, true) => Some(Edge::Bottom),
        (false, false) => None,
    };
    (width + right as u32, height + bottom as u32, edge)
}

/// The size an encoder that takes widths and heights in multiples of `align` (its [`CodecLimits`]) encodes `width` by
/// `height` at: padded with black on the right and bottom up to the next multiple, and the edge it padded.
pub fn aligned_dimensions(width: u32, height: u32, align: (u32, u32)) -> (u32, u32, Option<Edge>) {
    let up = |value: u32, step: u32| value.div_ceil(step.max(1)) * step.max(1);
    let (w, h) = (up(width, align.0), up(height, align.1));
    let edge = match (w != width, h != height) {
        (true, true) => Some(Edge::Both),
        (true, false) => Some(Edge::Right),
        (false, true) => Some(Edge::Bottom),
        (false, false) => None,
    };
    (w, h, edge)
}

/// The bitrate an encoder that needs a target is given when the person typed none: today's browser export's
/// (`videoQualityOptions` for WebCodecs, `src/export-video-quality.mjs`): `max(1 Mbit/s, width × height × fps × 0.18)`
/// scaled by the quality preset (Smaller file 0.55 gives 0.5, Recommended 0.8 gives 1, Higher quality 0.95 gives 1.6),
/// rounded and bounded to 0.1–80 Mbit/s. A phone's encoders take a bitrate, not FFmpeg's quality scale.
pub fn rate_target(width: u32, height: u32, fps: f64, quality: f64) -> u64 {
    let scale = if quality >= 0.95 {
        1.6
    } else if quality <= 0.55 {
        0.5
    } else {
        1.0
    };
    let baseline = (width as f64 * height as f64 * fps * 0.18).max(1e6);
    js_round((baseline * scale).clamp(100_000.0, 80e6)) as u64
}

/// What the encoder is asked for: a quality in 0..=1 kept beside an optional bitrate (VP9 with a bitrate still gets
/// its CRF from the quality).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    pub quality: f64,
    /// bit/s, as typed (rounded when it is handed to the encoder).
    pub bitrate: Option<f64>,
}

/// A video export, in terms every platform reads: what to make, at what size, rate and quality, with or without alpha
/// and sound. The export plans it (`styk_core::export::plan_video`) from the person's choices and the service's
/// [`Capabilities`]; each service derives its encoder's own request from it.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoRequest {
    pub container: Container,
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub total_frames: u32,
    pub rate: Rate,
    /// The frames keep their alpha in the file (WebM with VP9 on the desktop). Otherwise the producer composites them
    /// over black.
    pub alpha: bool,
    /// The most bytes the file may have.
    pub max_bytes: u64,
    /// A sound track follows (`VideoSession::write_audio` before the frames).
    pub audio: bool,
    /// A compressor installed on the computer that encodes instead of `codec` (Video for Windows, the format today's
    /// app calls Windows AVI). Only the Windows codec service takes such a request; `codec` is then not used.
    pub installed: Option<InstalledCodec>,
}

/// An installed Video for Windows compressor and the settings the person gave it (`desktop/vfw-export-service.cjs`).
#[derive(Clone, Debug, PartialEq)]
pub struct InstalledCodec {
    pub arch: Arch,
    pub handler: u32,
    pub keyframe_every: u32,
    pub supports_quality: bool,
    pub supports_keyframes: bool,
    pub supports_data_rate: bool,
    /// An opaque codec configuration saved by the helper's `--configure`.
    pub state_file: Option<PathBuf>,
}

impl VideoRequest {
    /// The request for `codec` in `container` with FFmpeg's alpha for it and no installed codec: what today's desktop
    /// export asks for.
    pub fn new(container: Container, codec: Codec, width: u32, height: u32, fps: f64, total_frames: u32, rate: Rate) -> VideoRequest {
        VideoRequest { container, codec, width, height, fps, total_frames, rate, alpha: codec.alpha(), max_bytes: MAX_OUTPUT_BYTES, audio: false, installed: None }
    }
}

/// The desktop's FFmpeg request: the neutral request's fields, with the alpha FFmpeg's codec has
/// ([`FfmpegRequest::from_request`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FfmpegRequest {
    pub container: Container,
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub total_frames: u32,
    pub rate: Rate,
    pub max_bytes: u64,
    /// A sound track follows (`VideoSession::write_audio` before `finish`).
    pub audio: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86,
    X64,
}

/// An installed Video for Windows codec and its settings (`desktop/vfw-export-service.cjs`).
#[derive(Clone, Debug, PartialEq)]
pub struct VfwRequest {
    pub arch: Arch,
    pub handler: u32,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub total_frames: u32,
    /// 0..=1; passed as `round(q * 10000)` only when the codec advertises quality, else -1.
    pub quality: f64,
    pub keyframe_every: u32,
    /// bit/s; passed as bytes per second only when the codec advertises a data rate.
    pub bitrate: u32,
    pub supports_quality: bool,
    pub supports_keyframes: bool,
    pub supports_data_rate: bool,
    /// An opaque codec configuration saved by the helper's `--configure`.
    pub state_file: Option<PathBuf>,
}

impl FfmpegRequest {
    /// What FFmpeg is asked for a neutral request: the same fields. It refuses an installed codec (another service's)
    /// and an alpha its codec does not have, which the plan never makes.
    pub fn from_request(request: &VideoRequest) -> Result<FfmpegRequest, VideoError> {
        if request.installed.is_some() {
            return Err(VideoError::Unavailable("This service encodes with FFmpeg.".into()));
        }
        if request.alpha != request.codec.alpha() {
            return Err(VideoError::Unavailable(format!("FFmpeg encodes {} {} transparency.", request.codec.id(), if request.codec.alpha() { "only with" } else { "without" })));
        }
        Ok(FfmpegRequest {
            container: request.container,
            codec: request.codec,
            width: request.width,
            height: request.height,
            fps: request.fps,
            total_frames: request.total_frames,
            rate: request.rate,
            max_bytes: request.max_bytes,
            audio: request.audio,
        })
    }
}

impl From<FfmpegRequest> for VideoRequest {
    /// The neutral request today's FFmpeg request was made from.
    fn from(request: FfmpegRequest) -> VideoRequest {
        VideoRequest {
            container: request.container,
            codec: request.codec,
            width: request.width,
            height: request.height,
            fps: request.fps,
            total_frames: request.total_frames,
            rate: request.rate,
            alpha: request.codec.alpha(),
            max_bytes: request.max_bytes,
            audio: request.audio,
            installed: None,
        }
    }
}

impl VfwRequest {
    /// What the Video for Windows helper is asked for a request naming an installed codec: its size, rate, frames and
    /// quality, the bitrate rounded (0 without one), and the codec's own settings.
    pub fn from_request(request: &VideoRequest) -> Result<VfwRequest, VideoError> {
        let Some(codec) = &request.installed else {
            return Err(VideoError::Unavailable("This service encodes with an installed Windows codec.".into()));
        };
        Ok(VfwRequest {
            arch: codec.arch,
            handler: codec.handler,
            width: request.width,
            height: request.height,
            fps: request.fps,
            total_frames: request.total_frames,
            quality: request.rate.quality,
            keyframe_every: codec.keyframe_every,
            bitrate: request.rate.bitrate.map_or(0, |bitrate| js_round(bitrate).clamp(0.0, u32::MAX as f64) as u32),
            supports_quality: codec.supports_quality,
            supports_keyframes: codec.supports_keyframes,
            supports_data_rate: codec.supports_data_rate,
            state_file: codec.state_file.clone(),
        })
    }
}

impl From<VfwRequest> for VideoRequest {
    /// The neutral request a Video for Windows request is derived from (an uncompressed AVI as far as the neutral fields
    /// go; the installed codec decides).
    fn from(request: VfwRequest) -> VideoRequest {
        VideoRequest {
            container: Container::Avi,
            codec: Codec::Rawvideo,
            width: request.width,
            height: request.height,
            fps: request.fps,
            total_frames: request.total_frames,
            rate: Rate { quality: request.quality, bitrate: (request.bitrate > 0).then_some(request.bitrate as f64) },
            alpha: false,
            max_bytes: VFW_MAX_OUTPUT_BYTES,
            audio: false,
            installed: Some(InstalledCodec {
                arch: request.arch,
                handler: request.handler,
                keyframe_every: request.keyframe_every,
                supports_quality: request.supports_quality,
                supports_keyframes: request.supports_keyframes,
                supports_data_rate: request.supports_data_rate,
                state_file: request.state_file,
            }),
        }
    }
}

/// What a frame handed to a session looks like: straight or black-matted RGBA, rows packed, of the input size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameLayout {
    pub width: u32,
    pub height: u32,
    pub bytes: usize,
    /// The producer composites over black (every codec without alpha); otherwise straight RGBA.
    pub matte: bool,
    /// Straight frames pass through the mapping of today's canvas step first (WebM with transparency): a translucent
    /// pixel's colour comes out of a canvas premultiplied and back, and the bytes of the file follow.
    pub legacy_canvas: bool,
    /// The size the encoder writes (a padded edge), and the edge when it differs.
    pub encoded: (u32, u32),
    pub edge: Option<Edge>,
}

/// A frame buffer on loan from a [`FramePool`]; dropping it returns it.
pub struct FrameBuf {
    data: Vec<u8>,
    pool: Arc<PoolInner>,
}

impl FrameBuf {
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn bytes_mut(&mut self) -> &mut Vec<u8> {
        &mut self.data
    }
}

impl Drop for FrameBuf {
    fn drop(&mut self) {
        let data = std::mem::take(&mut self.data);
        let mut free = self.pool.free.lock().unwrap_or_else(|e| e.into_inner());
        free.push(data);
        self.pool.available.notify_one();
    }
}

struct PoolInner {
    free: Mutex<Vec<Vec<u8>>>,
    available: Condvar,
}

/// A fixed number of frame buffers. The producer waits for a free one and never allocates; cancelling wakes the wait.
#[derive(Clone)]
pub struct FramePool {
    inner: Arc<PoolInner>,
    cancel: Cancel,
}

impl FramePool {
    pub fn new(buffers: usize, bytes: usize, cancel: &Cancel) -> FramePool {
        let inner = Arc::new(PoolInner { free: Mutex::new((0..buffers).map(|_| Vec::with_capacity(bytes)).collect()), available: Condvar::new() });
        let waker = inner.clone();
        cancel.on_cancel(move || {
            // Taking the lock first means a waiter that checked the flag has either not started waiting or is in `wait`.
            drop(waker.free.lock().unwrap_or_else(|e| e.into_inner()));
            waker.available.notify_all();
        });
        FramePool { inner, cancel: cancel.clone() }
    }

    /// A free buffer (empty, its capacity kept), or `Err(Cancelled)`.
    pub fn acquire(&self) -> Result<FrameBuf, VideoError> {
        let mut free = self.inner.free.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.cancel.is_cancelled() {
                return Err(VideoError::Cancelled);
            }
            if let Some(mut data) = free.pop() {
                data.clear();
                return Ok(FrameBuf { data, pool: self.inner.clone() });
            }
            free = self.inner.available.wait(free).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Buffers not on loan.
    pub fn idle(&self) -> usize {
        self.inner.free.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Preflight = 0,
    Rendering = 1,
    Finalizing = 2,
    Committing = 3,
    Done = 4,
}

/// Counters a UI or a tool reads while the export runs; written with atomics, never behind a lock.
#[derive(Default)]
pub struct Progress {
    submitted: AtomicU64,
    written: AtomicU64,
    encoded: AtomicU64,
    phase: AtomicU8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgressSnapshot {
    /// Frames handed to the session.
    pub submitted: u64,
    /// Frames written to the encoder's input.
    pub written: u64,
    /// Frames the encoder reports done.
    pub encoded: u64,
    pub phase: Phase,
}

impl Progress {
    pub fn snapshot(&self) -> ProgressSnapshot {
        let phase = match self.phase.load(Ordering::Relaxed) {
            0 => Phase::Preflight,
            1 => Phase::Rendering,
            2 => Phase::Finalizing,
            3 => Phase::Committing,
            _ => Phase::Done,
        };
        ProgressSnapshot { submitted: self.submitted.load(Ordering::Relaxed), written: self.written.load(Ordering::Relaxed), encoded: self.encoded.load(Ordering::Relaxed), phase }
    }

    pub fn set_phase(&self, phase: Phase) {
        self.phase.store(phase as u8, Ordering::Relaxed);
    }

    pub fn add_submitted(&self) {
        self.submitted.fetch_add(1, Ordering::Relaxed);
    }

    pub fn add_written(&self) {
        self.written.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_encoded(&self, frames: u64) {
        self.encoded.store(frames, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum VideoError {
    Cancelled,
    /// A request outside the limits: the localisation key of the message and its English text.
    Invalid { key: String, message: String },
    /// No working encoder, or the format is not offered by it.
    Unavailable(String),
    /// The destination cannot be written or replaced; named before any frame is drawn.
    Destination { path: PathBuf, message: String },
    /// The encoder failed or stopped; its last words.
    Encoder(String),
    /// The finished file could not be moved over the destination. It is kept at `artifact` for another try.
    CommitFailed { artifact: PathBuf, destination: PathBuf, message: String },
    Io(String),
}

impl std::fmt::Display for VideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VideoError::Cancelled => write!(f, "Video export cancelled."),
            VideoError::Invalid { message, .. } | VideoError::Unavailable(message) | VideoError::Encoder(message) | VideoError::Io(message) => write!(f, "{message}"),
            VideoError::Destination { path, message } => write!(f, "{}: {message}", path.display()),
            VideoError::CommitFailed { artifact, destination, message } => {
                write!(f, "The video is finished but could not be saved to {}: {message} (kept at {})", destination.display(), artifact.display())
            }
        }
    }
}

impl std::error::Error for VideoError {}

/// A video that was written to its destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Committed {
    pub path: PathBuf,
    pub bytes: u64,
    pub frames: u32,
}

/// One format and codec and whether the encoder offers it.
#[derive(Clone, Debug, PartialEq)]
pub struct CodecSupport {
    pub container: Container,
    pub codec: Codec,
    pub supported: bool,
    /// Why it is not offered: shown beside the choice.
    pub reason: Option<String>,
    /// The file keeps the frames' alpha (the desktop's VP9).
    pub alpha: bool,
    /// What the encoder takes, when it says (a phone's encoder); `None`: today's desktop limits (`video_limits`) are
    /// the only ones.
    pub limits: Option<CodecLimits>,
}

impl CodecSupport {
    /// A supported codec without limits of its own, keeping FFmpeg's alpha for it.
    pub fn offered(container: Container, codec: Codec) -> CodecSupport {
        CodecSupport { container, codec, supported: true, reason: None, alpha: codec.alpha(), limits: None }
    }

    /// A codec that is not offered, and why.
    pub fn refused(container: Container, codec: Codec, reason: impl Into<String>) -> CodecSupport {
        CodecSupport { container, codec, supported: false, reason: Some(reason.into()), alpha: false, limits: None }
    }
}

/// How an encoder keeps to a bitrate, where it says which it supports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BitrateModes {
    /// Variable bitrate: a target the encoder averages to.
    pub variable: bool,
    /// Constant bitrate.
    pub constant: bool,
    /// Constant quality: no bitrate, a quality level.
    pub quality: bool,
}

/// What one encoder of a device takes, found on the device at run time (the codec store on Android 16 and later, or by
/// configuring the encoder). Every range is inclusive.
#[derive(Clone, Debug, PartialEq)]
pub struct CodecLimits {
    /// The encoder's name on the device (`c2.exynos.h264.encoder`).
    pub encoder: String,
    /// A hardware encoder rather than one in software.
    pub hardware: bool,
    pub widths: (u32, u32),
    pub heights: (u32, u32),
    /// The encoded width and height are multiples of these: a frame is padded with black up to them
    /// ([`aligned_dimensions`]).
    pub alignment: (u32, u32),
    /// The most pixels of a frame, when it is less than the largest width by the largest height.
    pub max_pixels: Option<u64>,
    pub frame_rates: (f64, f64),
    /// bit/s.
    pub bitrates: (u64, u64),
    pub bitrate_modes: BitrateModes,
    /// The colour formats of the encoder's input buffers the service can fill, by Android's `COLOR_Format*` number.
    pub color_formats: Vec<i32>,
}

/// Whether the sound track of a container can be encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundSupport {
    pub container: Container,
    /// The sound codec's name, as messages name it (`aac`, `libopus`, `opus`).
    pub codec: String,
    pub supported: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Capabilities {
    pub available: bool,
    pub reason: Option<String>,
    pub version: String,
    /// Every format and codec the service knows, offered or not, in the order it prefers them (the default of a
    /// container is its first offered codec).
    pub codecs: Vec<CodecSupport>,
    /// The sound track of each container, when the service says; a container that is not listed takes its sound as
    /// today's desktop does (checked when the export begins).
    pub sound: Vec<SoundSupport>,
}

impl Capabilities {
    /// The row of `codec` in `container`.
    pub fn codec(&self, container: Container, codec: Codec) -> Option<&CodecSupport> {
        self.codecs.iter().find(|c| c.container == container && c.codec == codec)
    }

    /// The codec a request for `container` that names none gets: the first one offered. Without one, the first row (so
    /// the refusal gives its reason).
    pub fn default_codec(&self, container: Container) -> Option<&CodecSupport> {
        let mut rows = self.codecs.iter().filter(|c| c.container == container);
        let first = rows.clone().next();
        rows.find(|c| c.supported).or(first)
    }

    pub fn sound(&self, container: Container) -> Option<&SoundSupport> {
        self.sound.iter().find(|s| s.container == container)
    }
}

pub trait VideoService: Send + Sync {
    /// What the encoder offers. Blocking: probes the encoder, so call it from a job.
    fn capabilities(&self) -> Capabilities;

    /// Preflight and start: validates `request`, checks that `destination` can be written and replaced (before any
    /// frame is drawn), creates the job's staging directory beside it and starts the encoder. `cancel` ends it.
    fn begin(&self, destination: &Path, request: &VideoRequest, cancel: &Cancel) -> Result<Box<dyn VideoSession>, VideoError>;

    /// Tries again to move a finished video kept after [`VideoError::CommitFailed`] onto `destination`.
    fn retry_commit(&self, artifact: &Path, destination: &Path) -> Result<Committed, VideoError>;
}

pub trait VideoSession: Send {
    fn layout(&self) -> &FrameLayout;

    /// A free frame buffer to draw into; waits (cancellably) while the encoder is behind.
    fn acquire(&mut self) -> Result<FrameBuf, VideoError>;

    /// Hands a drawn frame over, in order. Never blocks on the encoder: the pool bounds the queue.
    fn submit(&mut self, frame: FrameBuf) -> Result<(), VideoError>;

    /// Appends stereo f32 samples (interleaved, finite, at most 1 in magnitude) of the 48 kHz mix.
    fn write_audio(&mut self, samples: &[f32]) -> Result<(), VideoError>;

    fn progress(&self) -> Arc<Progress>;

    /// The encoder process, for tools that measure or disturb it.
    fn encoder_pid(&self) -> Option<u32> {
        None
    }

    /// Closes the input, waits for the encoder, adds the sound, checks the result and moves it over the destination.
    fn finish(self: Box<Self>) -> Result<Committed, VideoError>;

    /// Ends the encoder and removes everything this job made; an existing destination is never touched.
    fn abort(self: Box<Self>);
}

/// A service that keeps what it is given, for tests of the code above it.
pub mod fake {
    use super::*;

    /// What a [`FakeVideoService`] session received.
    #[derive(Default)]
    pub struct Recording {
        pub frames: Vec<Vec<u8>>,
        pub audio: Vec<f32>,
        pub committed: bool,
        pub aborted: bool,
    }

    /// Records frames; fails once `fail_after` frames were recorded, when set. `offer` is what its `capabilities`
    /// answer (empty by default: available, with no codec rows).
    #[derive(Clone, Default)]
    pub struct FakeVideoService {
        pub recording: Arc<Mutex<Recording>>,
        pub fail_after: Option<usize>,
        pub offer: Option<Capabilities>,
        /// The requests `begin` was given.
        pub begun: Arc<Mutex<Vec<VideoRequest>>>,
    }

    impl VideoService for FakeVideoService {
        fn capabilities(&self) -> Capabilities {
            self.offer.clone().unwrap_or_else(|| Capabilities { available: true, reason: None, version: "fake".into(), codecs: Vec::new(), sound: Vec::new() })
        }

        fn begin(&self, _destination: &Path, request: &VideoRequest, cancel: &Cancel) -> Result<Box<dyn VideoSession>, VideoError> {
            self.begun.lock().unwrap().push(request.clone());
            let (width, height) = (request.width, request.height);
            let (matte, legacy, encoded, edge) = if request.installed.is_some() {
                (false, false, (width, height), None)
            } else {
                let align = self.offer.as_ref().and_then(|offer| offer.codec(request.container, request.codec)).and_then(|row| row.limits.as_ref()).map(|limits| limits.alignment);
                let (w, h, edge) = match align {
                    Some(align) => aligned_dimensions(width, height, align),
                    None => codec_dimensions(request.codec, width, height),
                };
                (!request.alpha, request.alpha, (w, h), edge)
            };
            let layout = FrameLayout { width, height, bytes: width as usize * height as usize * 4, matte, legacy_canvas: legacy, encoded, edge };
            let pool = FramePool::new(3, layout.bytes, cancel);
            Ok(Box::new(FakeSession { layout, pool, recording: self.recording.clone(), fail_after: self.fail_after, progress: Arc::new(Progress::default()), cancel: cancel.clone() }))
        }

        fn retry_commit(&self, artifact: &Path, _destination: &Path) -> Result<Committed, VideoError> {
            Ok(Committed { path: artifact.to_path_buf(), bytes: 0, frames: 0 })
        }
    }

    struct FakeSession {
        layout: FrameLayout,
        pool: FramePool,
        recording: Arc<Mutex<Recording>>,
        fail_after: Option<usize>,
        progress: Arc<Progress>,
        cancel: Cancel,
    }

    impl VideoSession for FakeSession {
        fn layout(&self) -> &FrameLayout {
            &self.layout
        }

        fn acquire(&mut self) -> Result<FrameBuf, VideoError> {
            self.pool.acquire()
        }

        fn submit(&mut self, frame: FrameBuf) -> Result<(), VideoError> {
            if self.cancel.is_cancelled() {
                return Err(VideoError::Cancelled);
            }
            let mut recording = self.recording.lock().unwrap();
            if self.fail_after == Some(recording.frames.len()) {
                return Err(VideoError::Encoder("the fake encoder stopped".into()));
            }
            recording.frames.push(frame.bytes().to_vec());
            self.progress.add_submitted();
            self.progress.add_written();
            Ok(())
        }

        fn write_audio(&mut self, samples: &[f32]) -> Result<(), VideoError> {
            self.recording.lock().unwrap().audio.extend_from_slice(samples);
            Ok(())
        }

        fn progress(&self) -> Arc<Progress> {
            self.progress.clone()
        }

        fn finish(self: Box<Self>) -> Result<Committed, VideoError> {
            let mut recording = self.recording.lock().unwrap();
            recording.committed = true;
            Ok(Committed { path: PathBuf::from("fake"), bytes: 0, frames: recording.frames.len() as u32 })
        }

        fn abort(self: Box<Self>) {
            self.recording.lock().unwrap().aborted = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_round_rounds_halves_up_and_keeps_the_double_below_a_half_down() {
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(0.49999999999999994), 0.0);
        assert_eq!(js_round(27.0), 27.0);
    }

    #[test]
    fn padding_is_for_yuv420p_codecs_only() {
        assert_eq!(codec_dimensions(Codec::H264, 65, 33), (66, 34, Some(Edge::Both)));
        assert_eq!(codec_dimensions(Codec::Wmv2, 64, 33), (64, 34, Some(Edge::Bottom)));
        assert_eq!(codec_dimensions(Codec::Mpeg4, 65, 32), (66, 32, Some(Edge::Right)));
        for codec in [Codec::Vp9, Codec::Ffv1, Codec::Rawvideo] {
            assert_eq!(codec_dimensions(codec, 65, 33), (65, 33, None), "{codec:?}");
        }
    }

    #[test]
    fn audio_length_follows_the_frame_count() {
        assert_eq!(audio_bytes(48, 24.0), 2 * 48_000 * 8);
        assert_eq!(audio_bytes(1, 29.97), 1602 * 8);
    }

    #[test]
    fn a_cancel_wakes_a_producer_waiting_for_a_buffer() {
        let cancel = Cancel::new();
        let pool = FramePool::new(1, 16, &cancel);
        let held = pool.acquire().unwrap();
        let waiting = {
            let pool = pool.clone();
            std::thread::spawn(move || pool.acquire().err())
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        cancel.cancel();
        assert_eq!(waiting.join().unwrap(), Some(VideoError::Cancelled));
        drop(held);
        assert_eq!(pool.idle(), 1);
    }

    fn ffmpeg_request() -> FfmpegRequest {
        FfmpegRequest { container: Container::Webm, codec: Codec::Vp9, width: 65, height: 33, fps: 29.97, total_frames: 12, rate: Rate { quality: 0.55, bitrate: Some(250_000.0) }, max_bytes: 1 << 20, audio: true }
    }

    #[test]
    fn an_ffmpeg_request_survives_the_neutral_request_unchanged() {
        for codec in [Codec::Vp9, Codec::H264, Codec::Mpeg4, Codec::Wmv2, Codec::Ffv1, Codec::Rawvideo] {
            let request = FfmpegRequest { codec, ..ffmpeg_request() };
            let neutral = VideoRequest::from(request.clone());
            assert_eq!(neutral.alpha, codec == Codec::Vp9, "{codec:?}");
            assert_eq!(FfmpegRequest::from_request(&neutral).unwrap(), request, "{codec:?}");
        }
    }

    #[test]
    fn ffmpeg_refuses_what_it_cannot_make_of_a_neutral_request() {
        let mut opaque_vp9 = VideoRequest::from(ffmpeg_request());
        opaque_vp9.alpha = false;
        assert!(matches!(FfmpegRequest::from_request(&opaque_vp9), Err(VideoError::Unavailable(_))));
        let installed = VideoRequest::from(vfw_request());
        assert!(matches!(FfmpegRequest::from_request(&installed), Err(VideoError::Unavailable(_))));
    }

    fn vfw_request() -> VfwRequest {
        VfwRequest {
            arch: Arch::X86,
            handler: 1668707181,
            width: 161,
            height: 91,
            fps: 23.976,
            total_frames: 10,
            quality: 0.9,
            keyframe_every: 5,
            bitrate: 800_000,
            supports_quality: true,
            supports_keyframes: false,
            supports_data_rate: true,
            state_file: Some(PathBuf::from("codec.state")),
        }
    }

    #[test]
    fn a_vfw_request_survives_the_neutral_request_unchanged() {
        for bitrate in [800_000, 0] {
            let request = VfwRequest { bitrate, ..vfw_request() };
            let neutral = VideoRequest::from(request.clone());
            assert!(neutral.installed.is_some() && !neutral.alpha);
            assert_eq!(VfwRequest::from_request(&neutral).unwrap(), request);
        }
        let plain = VideoRequest::from(ffmpeg_request());
        assert!(matches!(VfwRequest::from_request(&plain), Err(VideoError::Unavailable(_))));
    }

    #[test]
    fn a_vfw_bitrate_is_rounded_as_the_service_rounds_it() {
        let mut neutral = VideoRequest::from(vfw_request());
        neutral.rate.bitrate = Some(799_999.5);
        assert_eq!(VfwRequest::from_request(&neutral).unwrap().bitrate, 800_000);
    }

    #[test]
    fn the_rate_target_is_the_browsers() {
        // videoQualityOptions({width: 1280, height: 720, fps: 30, provider: 'WebCodecs'}) and its presets.
        assert_eq!(rate_target(1280, 720, 30.0, 0.8), 4_976_640);
        assert_eq!(rate_target(1280, 720, 30.0, 0.55), 2_488_320);
        assert_eq!(rate_target(1280, 720, 30.0, 0.95), 7_962_624);
        assert_eq!(rate_target(64, 36, 24.0, 0.55), 500_000, "the 1 Mbit/s floor, halved");
        assert_eq!(rate_target(7680, 4320, 120.0, 0.95), 80_000_000, "the 80 Mbit/s ceiling");
    }

    #[test]
    fn alignment_pads_up_to_the_encoders_multiple() {
        assert_eq!(aligned_dimensions(1280, 720, (2, 2)), (1280, 720, None));
        assert_eq!(aligned_dimensions(65, 33, (2, 2)), (66, 34, Some(Edge::Both)));
        assert_eq!(aligned_dimensions(1918, 1080, (16, 16)), (1920, 1088, Some(Edge::Both)));
        assert_eq!(aligned_dimensions(64, 33, (2, 1)), (64, 33, None));
        assert_eq!(aligned_dimensions(65, 33, (1, 2)), (65, 34, Some(Edge::Bottom)));
        assert_eq!(aligned_dimensions(65, 33, (0, 0)), (65, 33, None), "no alignment is one");
    }

    #[test]
    fn a_container_defaults_to_its_first_offered_codec() {
        let caps = Capabilities {
            available: true,
            codecs: vec![CodecSupport::refused(Container::Webm, Codec::Vp9, "no VP9 here"), CodecSupport::offered(Container::Webm, Codec::Vp8), CodecSupport::refused(Container::Avi, Codec::Mpeg4, "no AVI")],
            ..Capabilities::default()
        };
        assert_eq!(caps.default_codec(Container::Webm).map(|c| c.codec), Some(Codec::Vp8));
        assert_eq!(caps.default_codec(Container::Avi).map(|c| (c.codec, c.supported)), Some((Codec::Mpeg4, false)));
        assert!(caps.default_codec(Container::Mp4).is_none());
    }

    #[test]
    fn a_dropped_buffer_returns_to_the_pool() {
        let cancel = Cancel::new();
        let pool = FramePool::new(2, 16, &cancel);
        let a = pool.acquire().unwrap();
        let b = pool.acquire().unwrap();
        assert_eq!(pool.idle(), 0);
        drop(a);
        assert_eq!(pool.idle(), 1);
        drop(b);
        assert_eq!(pool.idle(), 2);
    }
}
