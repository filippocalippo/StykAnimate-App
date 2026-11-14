//! Owned handles over the NDK's media library (`libmediandk`): formats, codecs, the muxer and the extractor, each freed
//! when it is dropped. Functions newer than the app's lowest API level (26) are looked up at run time ([`optional`]), so
//! the library loads on every supported phone and a missing function is a missing feature, never a crash.
//!
//! Format keys are the framework's documented strings (`MediaFormat.KEY_*`), not the NDK's `AMEDIAFORMAT_KEY_*`
//! symbols: several of those exist only from API 28 or 29 and would not link for API 26.

use std::ffi::{c_char, c_void, CStr, CString};
use std::os::fd::RawFd;
use std::ptr::NonNull;

use ndk_sys as sys;

pub const CONFIGURE_ENCODE: u32 = 1;
pub const FLAG_KEY_FRAME: u32 = 1;
pub const FLAG_CODEC_CONFIG: u32 = 2;
pub const FLAG_END_OF_STREAM: u32 = 4;

/// `MediaCodecInfo.CodecCapabilities.COLOR_FormatYUV420Flexible`.
pub const COLOR_FLEXIBLE: i32 = 0x7F42_0888;
/// `MediaFormat.COLOR_STANDARD_*`, `COLOR_RANGE_LIMITED`, `COLOR_TRANSFER_SDR_VIDEO`.
pub const COLOR_STANDARD_BT709: i32 = 1;
pub const COLOR_STANDARD_BT601_PAL: i32 = 2;
pub const COLOR_STANDARD_BT601_NTSC: i32 = 4;
pub const COLOR_RANGE_LIMITED: i32 = 2;
pub const COLOR_TRANSFER_SDR_VIDEO: i32 = 3;
/// `MediaCodecInfo.EncoderCapabilities.BITRATE_MODE_*`.
pub const BITRATE_MODE_CQ: i32 = 0;
pub const BITRATE_MODE_VBR: i32 = 1;
pub const BITRATE_MODE_CBR: i32 = 2;
/// `MediaCodecInfo.CodecProfileLevel.AACObjectLC`.
pub const AAC_LC: i32 = 2;

/// Format keys (`MediaFormat.KEY_*`).
pub mod key {
    use std::ffi::CStr;
    pub const MIME: &CStr = c"mime";
    pub const WIDTH: &CStr = c"width";
    pub const HEIGHT: &CStr = c"height";
    pub const COLOR_FORMAT: &CStr = c"color-format";
    pub const BIT_RATE: &CStr = c"bitrate";
    pub const BITRATE_MODE: &CStr = c"bitrate-mode";
    pub const FRAME_RATE: &CStr = c"frame-rate";
    pub const I_FRAME_INTERVAL: &CStr = c"i-frame-interval";
    pub const COLOR_STANDARD: &CStr = c"color-standard";
    pub const COLOR_RANGE: &CStr = c"color-range";
    pub const COLOR_TRANSFER: &CStr = c"color-transfer";
    pub const PRIORITY: &CStr = c"priority";
    pub const STRIDE: &CStr = c"stride";
    pub const SLICE_HEIGHT: &CStr = c"slice-height";
    pub const SAMPLE_RATE: &CStr = c"sample-rate";
    pub const CHANNEL_COUNT: &CStr = c"channel-count";
    pub const AAC_PROFILE: &CStr = c"aac-profile";
    pub const MAX_INPUT_SIZE: &CStr = c"max-input-size";
    pub const DURATION: &CStr = c"durationUs";
}

/// A media status as a result.
pub fn check(status: sys::media_status_t, what: &str) -> Result<(), String> {
    if status == sys::media_status_t::AMEDIA_OK { Ok(()) } else { Err(format!("{what} failed (media status {})", status.0)) }
}

// --- functions newer than API 26, looked up in the library that is already loaded ---------------------------------

/// A function of `libmediandk.so` by name, or `None` on a phone whose Android is older than the function.
pub fn optional(name: &CStr) -> Option<NonNull<c_void>> {
    crate::android::system_symbol(c"libmediandk.so", name)
}

/// Declares a typed accessor for an optional function.
macro_rules! optional_fn {
    ($vis:vis $name:ident: fn($($arg:ty),*) -> $ret:ty) => {
        #[allow(non_snake_case)]
        $vis fn $name() -> Option<unsafe extern "C" fn($($arg),*) -> $ret> {
            static FOUND: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
            let address = *FOUND.get_or_init(|| $crate::android::video::media::optional(&std::ffi::CString::new(stringify!($name)).expect("a name")).map_or(0, |f| f.as_ptr() as usize));
            // SAFETY: the symbol has this signature in the NDK's headers for the API level it exists from.
            (address != 0).then(|| unsafe { std::mem::transmute::<usize, unsafe extern "C" fn($($arg),*) -> $ret>(address) })
        }
    };
}
pub(crate) use optional_fn;

optional_fn!(pub AMediaCodec_getInputFormat: fn(*mut sys::AMediaCodec) -> *mut sys::AMediaFormat);
optional_fn!(pub AMediaCodec_getName: fn(*mut sys::AMediaCodec, *mut *mut c_char) -> sys::media_status_t);
optional_fn!(pub AMediaCodec_releaseName: fn(*mut sys::AMediaCodec, *mut c_char) -> ());

// --- formats ---------------------------------------------------------------------------------------------------------

pub struct Format(NonNull<sys::AMediaFormat>);

// SAFETY: a format is plain data the framework does not share with another thread.
unsafe impl Send for Format {}

impl Format {
    pub fn new() -> Format {
        // SAFETY: allocates a new, empty format.
        Format(NonNull::new(unsafe { sys::AMediaFormat_new() }).expect("AMediaFormat_new returned null"))
    }

    /// Takes ownership of a format the framework returned to the caller.
    ///
    /// # Safety
    /// `raw` must be a format the caller owns (null is `None`).
    pub unsafe fn owned(raw: *mut sys::AMediaFormat) -> Option<Format> {
        NonNull::new(raw).map(Format)
    }

    pub fn as_ptr(&self) -> *mut sys::AMediaFormat {
        self.0.as_ptr()
    }

    pub fn set_str(&mut self, key: &CStr, value: &str) {
        let value = CString::new(value).expect("no NUL in a format value");
        // SAFETY: the format is live; the framework copies the string.
        unsafe { sys::AMediaFormat_setString(self.as_ptr(), key.as_ptr(), value.as_ptr()) }
    }

    pub fn set_i32(&mut self, key: &CStr, value: i32) {
        // SAFETY: the format is live.
        unsafe { sys::AMediaFormat_setInt32(self.as_ptr(), key.as_ptr(), value) }
    }

    pub fn set_f32(&mut self, key: &CStr, value: f32) {
        // SAFETY: the format is live.
        unsafe { sys::AMediaFormat_setFloat(self.as_ptr(), key.as_ptr(), value) }
    }

    pub fn i32(&self, key: &CStr) -> Option<i32> {
        let mut value = 0;
        // SAFETY: the format is live; `value` is written only on success.
        unsafe { sys::AMediaFormat_getInt32(self.as_ptr(), key.as_ptr(), &mut value) }.then_some(value)
    }

    pub fn i64(&self, key: &CStr) -> Option<i64> {
        let mut value = 0;
        // SAFETY: as above.
        unsafe { sys::AMediaFormat_getInt64(self.as_ptr(), key.as_ptr(), &mut value) }.then_some(value)
    }

    pub fn string(&self, key: &CStr) -> Option<String> {
        let mut value: *const c_char = std::ptr::null();
        // SAFETY: the string is owned by the format and valid while it lives; it is copied at once.
        unsafe { sys::AMediaFormat_getString(self.as_ptr(), key.as_ptr(), &mut value) && !value.is_null() }.then(|| unsafe { CStr::from_ptr(value) }.to_string_lossy().into_owned())
    }

    /// The framework's description of the format, for messages and logs.
    pub fn describe(&self) -> String {
        // SAFETY: the string is owned by the format and valid until the next call on it; copied at once.
        let text = unsafe { sys::AMediaFormat_toString(self.as_ptr()) };
        if text.is_null() { String::new() } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned() }
    }
}

impl Default for Format {
    fn default() -> Format {
        Format::new()
    }
}

impl Drop for Format {
    fn drop(&mut self) {
        // SAFETY: owned, deleted once.
        unsafe { sys::AMediaFormat_delete(self.as_ptr()) };
    }
}

// --- codecs ----------------------------------------------------------------------------------------------------------

/// What a codec's output queue gave.
pub enum Output {
    Buffer { index: usize, info: sys::AMediaCodecBufferInfo },
    FormatChanged,
    TryAgain,
    /// A negative status the codec answered (an error).
    Failed(isize),
}

pub struct Codec {
    raw: NonNull<sys::AMediaCodec>,
    started: bool,
}

// SAFETY: a codec is used from one thread at a time (the session's encoder thread owns it).
unsafe impl Send for Codec {}

impl Codec {
    pub fn by_name(name: &str) -> Option<Codec> {
        let name = CString::new(name).ok()?;
        // SAFETY: a valid C string; null is no codec.
        NonNull::new(unsafe { sys::AMediaCodec_createCodecByName(name.as_ptr()) }).map(|raw| Codec { raw, started: false })
    }

    pub fn encoder_for(media_type: &str) -> Option<Codec> {
        let media_type = CString::new(media_type).ok()?;
        // SAFETY: as above.
        NonNull::new(unsafe { sys::AMediaCodec_createEncoderByType(media_type.as_ptr()) }).map(|raw| Codec { raw, started: false })
    }

    fn ptr(&self) -> *mut sys::AMediaCodec {
        self.raw.as_ptr()
    }

    pub fn configure_encoder(&mut self, format: &Format) -> Result<(), String> {
        // SAFETY: a live codec and format; no surface and no crypto.
        check(unsafe { sys::AMediaCodec_configure(self.ptr(), format.as_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), CONFIGURE_ENCODE) }, "configuring the encoder")
    }

    pub fn start(&mut self) -> Result<(), String> {
        // SAFETY: a configured codec.
        check(unsafe { sys::AMediaCodec_start(self.ptr()) }, "starting the encoder")?;
        self.started = true;
        Ok(())
    }

    /// The codec's name on the device (API 28 and later).
    pub fn name(&self) -> Option<String> {
        let (get, release) = (AMediaCodec_getName()?, AMediaCodec_releaseName()?);
        let mut name: *mut c_char = std::ptr::null_mut();
        // SAFETY: the name is owned by the codec until released, and copied before that.
        unsafe {
            if get(self.ptr(), &mut name) != sys::media_status_t::AMEDIA_OK || name.is_null() {
                return None;
            }
            let copy = CStr::from_ptr(name).to_string_lossy().into_owned();
            release(self.ptr(), name);
            Some(copy)
        }
    }

    /// The format the codec takes its input in, once configured (API 28 and later).
    pub fn input_format(&self) -> Option<Format> {
        let get = AMediaCodec_getInputFormat()?;
        // SAFETY: the caller owns the returned format.
        unsafe { Format::owned(get(self.ptr())) }
    }

    pub fn output_format(&self) -> Option<Format> {
        // SAFETY: the caller owns the returned format.
        unsafe { Format::owned(sys::AMediaCodec_getOutputFormat(self.ptr())) }
    }

    /// An input buffer's index, or `None` when none is free within `timeout_us`; `Err` on a codec error.
    pub fn dequeue_input(&mut self, timeout_us: i64) -> Result<Option<usize>, String> {
        // SAFETY: a started codec.
        let index = unsafe { sys::AMediaCodec_dequeueInputBuffer(self.ptr(), timeout_us) };
        match index {
            i if i >= 0 => Ok(Some(i as usize)),
            -1 => Ok(None),
            other => Err(format!("the encoder refused an input buffer ({other})")),
        }
    }

    /// The bytes of input buffer `index`, dequeued and not yet queued.
    pub fn input_buffer(&mut self, index: usize) -> Result<&mut [u8], String> {
        let mut size = 0usize;
        // SAFETY: the buffer belongs to the caller between dequeue and queue; `&mut self` keeps it unique.
        let data = unsafe { sys::AMediaCodec_getInputBuffer(self.ptr(), index, &mut size) };
        if data.is_null() {
            return Err("the encoder gave no input buffer".into());
        }
        // SAFETY: `size` bytes at `data`, valid until the buffer is queued.
        Ok(unsafe { std::slice::from_raw_parts_mut(data, size) })
    }

    pub fn queue_input(&mut self, index: usize, size: usize, time_us: u64, flags: u32) -> Result<(), String> {
        // SAFETY: a dequeued buffer of this codec.
        check(unsafe { sys::AMediaCodec_queueInputBuffer(self.ptr(), index, 0, size, time_us, flags) }, "queueing a frame")
    }

    pub fn dequeue_output(&mut self, timeout_us: i64) -> Output {
        let mut info = sys::AMediaCodecBufferInfo { offset: 0, size: 0, presentationTimeUs: 0, flags: 0 };
        // SAFETY: a started codec; `info` is written on a buffer.
        let index = unsafe { sys::AMediaCodec_dequeueOutputBuffer(self.ptr(), &mut info, timeout_us) };
        match index {
            i if i >= 0 => Output::Buffer { index: i as usize, info },
            -1 => Output::TryAgain,
            -2 => Output::FormatChanged,
            // The buffers changed: the next call returns them; nothing to do with the NDK's per-index access.
            -3 => Output::TryAgain,
            other => Output::Failed(other),
        }
    }

    /// The bytes of output buffer `index`, held until [`Codec::release_output`].
    pub fn output_buffer(&self, index: usize) -> Result<&[u8], String> {
        let mut size = 0usize;
        // SAFETY: an output buffer the caller holds.
        let data = unsafe { sys::AMediaCodec_getOutputBuffer(self.ptr(), index, &mut size) };
        if data.is_null() {
            return Err("the encoder gave no output buffer".into());
        }
        // SAFETY: valid until released.
        Ok(unsafe { std::slice::from_raw_parts(data, size) })
    }

    pub fn release_output(&mut self, index: usize) {
        // SAFETY: an output buffer of this codec, released once.
        unsafe { sys::AMediaCodec_releaseOutputBuffer(self.ptr(), index, false) };
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        // SAFETY: owned; stopped if started, then deleted once.
        unsafe {
            if self.started {
                sys::AMediaCodec_stop(self.ptr());
            }
            sys::AMediaCodec_delete(self.ptr());
        }
    }
}

// --- the muxer -------------------------------------------------------------------------------------------------------

pub struct Muxer {
    raw: NonNull<sys::AMediaMuxer>,
}

// SAFETY: used from one thread at a time (the encoder thread).
unsafe impl Send for Muxer {}

impl Muxer {
    /// A muxer writing MP4 (`webm` false) or WebM into `fd`, a file open for reading and writing.
    pub fn new(fd: RawFd, webm: bool) -> Option<Muxer> {
        let format = if webm { sys::OutputFormat::AMEDIAMUXER_OUTPUT_FORMAT_WEBM } else { sys::OutputFormat::AMEDIAMUXER_OUTPUT_FORMAT_MPEG_4 };
        // SAFETY: the muxer duplicates nothing and writes through `fd`, which outlives it (the session holds the file).
        NonNull::new(unsafe { sys::AMediaMuxer_new(fd, format) }).map(|raw| Muxer { raw })
    }

    pub fn add_track(&mut self, format: &Format) -> Result<usize, String> {
        // SAFETY: a live muxer and format.
        let track = unsafe { sys::AMediaMuxer_addTrack(self.raw.as_ptr(), format.as_ptr()) };
        if track < 0 { Err(format!("the muxer refused a track ({track}): {}", format.describe())) } else { Ok(track as usize) }
    }

    pub fn start(&mut self) -> Result<(), String> {
        // SAFETY: a muxer with its tracks.
        check(unsafe { sys::AMediaMuxer_start(self.raw.as_ptr()) }, "starting the muxer")
    }

    pub fn write(&mut self, track: usize, data: &[u8], info: &sys::AMediaCodecBufferInfo) -> Result<(), String> {
        let at = sys::AMediaCodecBufferInfo { offset: 0, size: data.len() as i32, presentationTimeUs: info.presentationTimeUs, flags: info.flags };
        // SAFETY: `data` holds `at.size` bytes for the duration of the call.
        check(unsafe { sys::AMediaMuxer_writeSampleData(self.raw.as_ptr(), track, data.as_ptr(), &at) }, "writing a sample")
    }

    /// Writes the container's index and closes the tracks.
    pub fn stop(&mut self) -> Result<(), String> {
        // SAFETY: a started muxer.
        check(unsafe { sys::AMediaMuxer_stop(self.raw.as_ptr()) }, "finishing the file")
    }
}

impl Drop for Muxer {
    fn drop(&mut self) {
        // SAFETY: owned, deleted once. An unstopped muxer is abandoned; its file is removed by the session.
        unsafe { sys::AMediaMuxer_delete(self.raw.as_ptr()) };
    }
}

// --- the extractor ---------------------------------------------------------------------------------------------------

pub struct Extractor {
    raw: NonNull<sys::AMediaExtractor>,
}

impl Extractor {
    /// Reads the media file open at `fd` (`length` bytes from its start).
    pub fn open(fd: RawFd, length: u64) -> Result<Extractor, String> {
        // SAFETY: allocates an extractor.
        let raw = NonNull::new(unsafe { sys::AMediaExtractor_new() }).ok_or("no media extractor")?;
        let extractor = Extractor { raw };
        // SAFETY: a live extractor and an open file.
        check(unsafe { sys::AMediaExtractor_setDataSourceFd(raw.as_ptr(), fd, 0, length as i64) }, "reading the file")?;
        Ok(extractor)
    }

    pub fn tracks(&self) -> usize {
        // SAFETY: live.
        unsafe { sys::AMediaExtractor_getTrackCount(self.raw.as_ptr()) }
    }

    pub fn track_format(&self, track: usize) -> Option<Format> {
        // SAFETY: the caller owns the returned format.
        unsafe { Format::owned(sys::AMediaExtractor_getTrackFormat(self.raw.as_ptr(), track)) }
    }

    pub fn select(&mut self, track: usize) -> Result<(), String> {
        // SAFETY: live.
        check(unsafe { sys::AMediaExtractor_selectTrack(self.raw.as_ptr(), track) }, "selecting a track")
    }

    /// The current sample's track, time in microseconds and flags, or `None` at the end.
    pub fn sample(&mut self) -> Option<(usize, i64, u32)> {
        // SAFETY: live.
        unsafe {
            let track = sys::AMediaExtractor_getSampleTrackIndex(self.raw.as_ptr());
            if track < 0 {
                return None;
            }
            Some((track as usize, sys::AMediaExtractor_getSampleTime(self.raw.as_ptr()), sys::AMediaExtractor_getSampleFlags(self.raw.as_ptr())))
        }
    }

    /// Copies the current sample into `buffer` and returns its size.
    pub fn read(&mut self, buffer: &mut [u8]) -> Option<usize> {
        // SAFETY: live; writes at most `buffer.len()` bytes.
        let size = unsafe { sys::AMediaExtractor_readSampleData(self.raw.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
        (size >= 0).then_some(size as usize)
    }

    pub fn advance(&mut self) -> bool {
        // SAFETY: live.
        unsafe { sys::AMediaExtractor_advance(self.raw.as_ptr()) }
    }
}

impl Drop for Extractor {
    fn drop(&mut self) {
        // SAFETY: owned, deleted once.
        unsafe { sys::AMediaExtractor_delete(self.raw.as_ptr()) };
    }
}
