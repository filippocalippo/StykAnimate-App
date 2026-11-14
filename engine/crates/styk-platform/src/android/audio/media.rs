//! Compressed recordings decoded by the phone: the NDK's media extractor finds the first sound track, the media codec
//! decodes it (whatever this phone decodes: MP3, AAC, Ogg Vorbis, Opus, FLAC, AMR, ...), and the [`Pipeline`] makes the
//! 48 kHz stereo 16-bit WAV the core reads, as FFmpeg makes it on the desktop.
//!
//! The recording reaches the extractor through a shared-memory file (API 26) rather than a temporary file: nothing of it
//! is written to storage, and the copy is released when the decode ends. The decode runs on the caller's thread (the
//! core's preparing worker or its import lane, never the interface thread), looks at `cancel` at least every 10 ms, and
//! ends after two minutes as the desktop's does.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use ndk_sys as sys;
use styk_services::audio::{AudioDecoder, AudioError, RATE};
use styk_services::Cancel;

use super::pipeline::{Decoded, Format, Pipeline};

/// The desktop decoder's limits: the recording, and how long a decode may take.
const MAX_INPUT: usize = 32 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(120);
/// How long one wait for the codec lasts: the most a cancel waits for.
const WAIT_US: i64 = 10_000;
/// Android's `AudioFormat.ENCODING_PCM_16BIT` and `ENCODING_PCM_FLOAT`.
const PCM_16: i32 = 2;
const PCM_FLOAT: i32 = 4;
/// The decoder delay of MPEG audio layer III, which Android's MP3 decoder drops itself (FFmpeg skips it with the
/// encoder's delay, and counts it in the encoder's padding at the end).
const MP3_DECODER_DELAY: u64 = 529;

unsafe extern "C" {
    fn mmap(address: *mut c_void, length: usize, protection: c_int, flags: c_int, fd: c_int, offset: i64) -> *mut c_void;
    fn munmap(address: *mut c_void, length: usize) -> c_int;
}

/// What a decode found, for tests and diagnostics.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub mime: String,
    /// The track's rate and channels as the extractor states them.
    pub track_rate: u32,
    pub track_channels: u32,
    pub duration_us: i64,
    /// The encoder's priming and padding the extractor read, and what the pipeline cut.
    pub encoder_delay: u64,
    pub encoder_padding: u64,
    /// Compressed frames read from the track.
    pub units: u64,
    /// Whether the codec gave float samples (asked for) or 16-bit.
    pub float: bool,
    pub decoded: Decoded,
}

/// The decoder of compressed recordings on Android.
#[derive(Default)]
pub struct MediaDecoder;

impl MediaDecoder {
    pub fn new() -> MediaDecoder {
        MediaDecoder
    }

    /// [`AudioDecoder::decode`], with what the decode found.
    pub fn decode_with_report(&self, original: &[u8], expected_seconds: f64, reserve: &mut dyn FnMut(u64) -> Result<(), AudioError>, cancel: &Cancel) -> Result<(Vec<u8>, Report), AudioError> {
        if original.is_empty() || original.len() > MAX_INPUT {
            return Err(AudioError::Decode("Audio recordings must be at most 32 MiB.".into()));
        }
        if cancel.is_cancelled() {
            return Err(AudioError::Cancelled);
        }
        let memory = SharedFile::with(original)?;
        let extractor = Extractor::open(&memory)?;
        let (track, format) = extractor.sound_track()?;
        let mime = format.string(c"mime").unwrap_or_default();
        let mut report = Report {
            track_rate: format.int(c"sample-rate").unwrap_or(0).max(0) as u32,
            track_channels: format.int(c"channel-count").unwrap_or(0).max(0) as u32,
            duration_us: format.long(c"durationUs").unwrap_or(0),
            encoder_delay: format.int(c"encoder-delay").unwrap_or(0).max(0) as u64,
            encoder_padding: format.int(c"encoder-padding").unwrap_or(0).max(0) as u64,
            mime,
            ..Report::default()
        };
        extractor.select(track)?;
        // The codec is told of no priming or padding: the pipeline cuts them, the same way on every phone.
        format.set_int(c"encoder-delay", 0);
        format.set_int(c"encoder-padding", 0);
        let codec = Codec::decoder(&report.mime, &format)?;
        let seconds = if expected_seconds.is_finite() && expected_seconds > 0.0 { expected_seconds } else { report.duration_us.max(0) as f64 / 1e6 };
        let mut pipeline = Pipeline::new((seconds * RATE as f64).ceil() as u64, report.encoder_delay, report.encoder_padding, reserve)?;
        let started = Instant::now();
        let (mut input_done, mut output_done) = (false, false);
        let mut format_known = false;
        while !output_done {
            if cancel.is_cancelled() {
                return Err(AudioError::Cancelled);
            }
            if started.elapsed() > TIMEOUT {
                return Err(AudioError::Decode("Audio decoding timed out.".into()));
            }
            if !input_done {
                if let Some((index, buffer)) = codec.input(if format_known { 0 } else { WAIT_US })? {
                    match extractor.read(buffer) {
                        Some((size, time)) => {
                            codec.queue(index, size, time, 0)?;
                            report.units += 1;
                            extractor.advance();
                        }
                        None => {
                            codec.queue(index, 0, 0, sys::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32)?;
                            input_done = true;
                        }
                    }
                }
            }
            match codec.output(WAIT_US)? {
                Output::Later => {}
                Output::Format => {
                    let out = codec.output_format()?;
                    let rate = out.int(c"sample-rate").unwrap_or(report.track_rate as i32).max(0) as u32;
                    let channels = out.int(c"channel-count").unwrap_or(report.track_channels as i32).max(0) as usize;
                    let mask = out.int(c"channel-mask").unwrap_or(0) as u32;
                    report.float = match out.int(c"pcm-encoding").unwrap_or(PCM_16) {
                        PCM_16 => false,
                        PCM_FLOAT => true,
                        other => return Err(AudioError::Decode(format!("the decoder gives samples of encoding {other}"))),
                    };
                    pipeline.set_format(Format { rate, channels, mask })?;
                    format_known = true;
                }
                Output::Buffer { index, bytes, end } => {
                    if !format_known {
                        // A codec that never announced its format: the track's.
                        let out = codec.output_format()?;
                        let rate = out.int(c"sample-rate").unwrap_or(report.track_rate as i32).max(0) as u32;
                        let channels = out.int(c"channel-count").unwrap_or(report.track_channels as i32).max(0) as usize;
                        report.float = out.int(c"pcm-encoding") == Some(PCM_FLOAT);
                        pipeline.set_format(Format { rate, channels, mask: 0 })?;
                        format_known = true;
                    }
                    let pushed = pipeline.push_bytes(bytes, report.float);
                    codec.release(index);
                    pushed?;
                    output_done = end || pipeline.is_full();
                }
            }
        }
        // FFmpeg counts MPEG layer III's decoder delay in the encoder's padding and skips it at the start; Android's MP3
        // decoder drops it at the start itself, so the same samples remain when that much less padding is cut at the end.
        if report.mime == "audio/mpeg" && report.encoder_padding > 0 {
            let spf: u64 = if report.track_rate >= 32_000 { 1152 } else { 576 };
            let given = pipeline.source_frames();
            if report.units * spf >= MP3_DECODER_DELAY && given + MP3_DECODER_DELAY == report.units * spf {
                pipeline.set_padding(report.encoder_padding.saturating_sub(MP3_DECODER_DELAY))?;
            }
        }
        let (wav, decoded) = pipeline.finish()?;
        report.decoded = decoded;
        Ok((wav, report))
    }
}

impl AudioDecoder for MediaDecoder {
    fn decode(&self, original: &[u8], expected_seconds: f64, reserve: &mut dyn FnMut(u64) -> Result<(), AudioError>, cancel: &Cancel) -> Result<Vec<u8>, AudioError> {
        self.decode_with_report(original, expected_seconds, reserve, cancel).map(|(wav, _)| wav)
    }
}

/// The recording in an anonymous shared-memory file, which the extractor reads by descriptor.
struct SharedFile {
    fd: c_int,
    len: usize,
}

impl SharedFile {
    fn with(bytes: &[u8]) -> Result<SharedFile, AudioError> {
        const PROT_READ: c_int = 1;
        const PROT_WRITE: c_int = 2;
        const MAP_SHARED: c_int = 1;
        // SAFETY: a new region of `len` bytes, mapped, filled and unmapped; the descriptor is owned by the value.
        unsafe {
            let fd = sys::ASharedMemory_create(c"styk-recording".as_ptr(), bytes.len());
            if fd < 0 {
                return Err(AudioError::Io("the recording could not be handed to the decoder (shared memory)".into()));
            }
            let file = SharedFile { fd, len: bytes.len() };
            let map = mmap(std::ptr::null_mut(), bytes.len(), PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
            if map as isize == -1 || map.is_null() {
                return Err(AudioError::Io("the recording could not be handed to the decoder (mapping)".into()));
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), map.cast::<u8>(), bytes.len());
            munmap(map, bytes.len());
            Ok(file)
        }
    }
}

impl Drop for SharedFile {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { sys::close(self.fd) };
    }
}

struct MediaFormat(NonNull<sys::AMediaFormat>);

impl MediaFormat {
    fn int(&self, key: &CStr) -> Option<i32> {
        let mut value = 0i32;
        // SAFETY: the format is alive; the key is a NUL-terminated string.
        unsafe { sys::AMediaFormat_getInt32(self.0.as_ptr(), key.as_ptr(), &mut value) }.then_some(value)
    }
    fn long(&self, key: &CStr) -> Option<i64> {
        let mut value = 0i64;
        // SAFETY: as above.
        unsafe { sys::AMediaFormat_getInt64(self.0.as_ptr(), key.as_ptr(), &mut value) }.then_some(value)
    }
    fn string(&self, key: &CStr) -> Option<String> {
        let mut value: *const c_char = std::ptr::null();
        // SAFETY: the string belongs to the format and is copied before the format can change.
        let found = unsafe { sys::AMediaFormat_getString(self.0.as_ptr(), key.as_ptr(), &mut value) };
        (found && !value.is_null()).then(|| unsafe { CStr::from_ptr(value) }.to_string_lossy().into_owned())
    }
    fn set_int(&self, key: &CStr, value: i32) {
        // SAFETY: the format is alive.
        unsafe { sys::AMediaFormat_setInt32(self.0.as_ptr(), key.as_ptr(), value) };
    }
}

impl Drop for MediaFormat {
    fn drop(&mut self) {
        // SAFETY: deleted once.
        unsafe { sys::AMediaFormat_delete(self.0.as_ptr()) };
    }
}

struct Extractor<'a> {
    raw: NonNull<sys::AMediaExtractor>,
    _source: &'a SharedFile,
}

impl<'a> Extractor<'a> {
    fn open(source: &'a SharedFile) -> Result<Extractor<'a>, AudioError> {
        // SAFETY: a new extractor, deleted by the value's drop.
        let raw = NonNull::new(unsafe { sys::AMediaExtractor_new() }).ok_or_else(|| AudioError::Unavailable("the phone's media extractor is unavailable".into()))?;
        let extractor = Extractor { raw, _source: source };
        // SAFETY: the descriptor stays open for the extractor's life (it borrows the file).
        let status = unsafe { sys::AMediaExtractor_setDataSourceFd(raw.as_ptr(), source.fd, 0, source.len as i64) };
        if status.0 != 0 {
            return Err(AudioError::Decode(format!("This recording could not be read (the phone's media extractor answered {}).", status.0)));
        }
        Ok(extractor)
    }

    /// The first sound track and its format.
    fn sound_track(&self) -> Result<(usize, MediaFormat), AudioError> {
        // SAFETY: the extractor is open.
        let count = unsafe { sys::AMediaExtractor_getTrackCount(self.raw.as_ptr()) };
        for track in 0..count {
            // SAFETY: a format the caller owns (deleted by MediaFormat's drop).
            let Some(raw) = NonNull::new(unsafe { sys::AMediaExtractor_getTrackFormat(self.raw.as_ptr(), track) }) else { continue };
            let format = MediaFormat(raw);
            if format.string(c"mime").is_some_and(|mime| mime.starts_with("audio/")) {
                return Ok((track, format));
            }
        }
        Err(AudioError::Decode("This file holds no sound.".into()))
    }

    fn select(&self, track: usize) -> Result<(), AudioError> {
        // SAFETY: the extractor is open and the track exists.
        let status = unsafe { sys::AMediaExtractor_selectTrack(self.raw.as_ptr(), track) };
        if status.0 != 0 {
            return Err(AudioError::Decode(format!("the sound track could not be selected ({})", status.0)));
        }
        Ok(())
    }

    /// The next compressed frame into `buffer`: its size and time, or `None` at the end.
    fn read(&self, buffer: &mut [u8]) -> Option<(usize, i64)> {
        // SAFETY: the buffer is the codec's input buffer of this length.
        let size = unsafe { sys::AMediaExtractor_readSampleData(self.raw.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
        if size < 0 {
            return None;
        }
        // SAFETY: the extractor is open.
        let time = unsafe { sys::AMediaExtractor_getSampleTime(self.raw.as_ptr()) };
        Some((size as usize, time.max(0)))
    }

    fn advance(&self) {
        // SAFETY: the extractor is open.
        unsafe { sys::AMediaExtractor_advance(self.raw.as_ptr()) };
    }
}

impl Drop for Extractor<'_> {
    fn drop(&mut self) {
        // SAFETY: deleted once.
        unsafe { sys::AMediaExtractor_delete(self.raw.as_ptr()) };
    }
}

enum Output<'a> {
    Later,
    Format,
    Buffer { index: usize, bytes: &'a [u8], end: bool },
}

struct Codec {
    raw: NonNull<sys::AMediaCodec>,
}

impl Codec {
    /// A decoder of `mime`, configured with the track's format, asking for float samples (and accepting 16-bit).
    fn decoder(mime: &str, format: &MediaFormat) -> Result<Codec, AudioError> {
        let name = CString::new(mime).map_err(|_| AudioError::Decode("the recording's type is not valid".into()))?;
        // SAFETY: a new codec, deleted by the value's drop.
        let raw = NonNull::new(unsafe { sys::AMediaCodec_createDecoderByType(name.as_ptr()) }).ok_or_else(|| AudioError::Decode(format!("This phone cannot decode {mime} recordings.")))?;
        let codec = Codec { raw };
        format.set_int(c"pcm-encoding", PCM_FLOAT);
        // SAFETY: the codec and the format are alive; no surface and no crypto for sound.
        let mut status = unsafe { sys::AMediaCodec_configure(raw.as_ptr(), format.0.as_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), 0) };
        if status.0 != 0 {
            // A decoder that refuses float output is asked again for its own 16-bit samples.
            format.set_int(c"pcm-encoding", PCM_16);
            // SAFETY: as above.
            status = unsafe { sys::AMediaCodec_configure(raw.as_ptr(), format.0.as_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), 0) };
        }
        if status.0 != 0 {
            return Err(AudioError::Decode(format!("The phone's {mime} decoder refused this recording ({}).", status.0)));
        }
        // SAFETY: configured.
        let status = unsafe { sys::AMediaCodec_start(raw.as_ptr()) };
        if status.0 != 0 {
            return Err(AudioError::Decode(format!("The phone's {mime} decoder did not start ({}).", status.0)));
        }
        Ok(codec)
    }

    fn input(&self, wait_us: i64) -> Result<Option<(usize, &mut [u8])>, AudioError> {
        // SAFETY: the codec is started.
        let index = unsafe { sys::AMediaCodec_dequeueInputBuffer(self.raw.as_ptr(), wait_us) };
        if index < 0 {
            return Ok(None);
        }
        let mut size = 0usize;
        // SAFETY: the buffer of a dequeued index is the caller's until it is queued.
        let data = unsafe { sys::AMediaCodec_getInputBuffer(self.raw.as_ptr(), index as usize, &mut size) };
        if data.is_null() {
            return Err(AudioError::Decode("the decoder gave no input buffer".into()));
        }
        Ok(Some((index as usize, unsafe { std::slice::from_raw_parts_mut(data, size) })))
    }

    fn queue(&self, index: usize, size: usize, time: i64, flags: u32) -> Result<(), AudioError> {
        // SAFETY: the index was dequeued and `size` bytes of its buffer are filled.
        let status = unsafe { sys::AMediaCodec_queueInputBuffer(self.raw.as_ptr(), index, 0, size, time as u64, flags) };
        if status.0 != 0 {
            return Err(AudioError::Decode(format!("the decoder refused the recording's data ({})", status.0)));
        }
        Ok(())
    }

    fn output(&self, wait_us: i64) -> Result<Output<'_>, AudioError> {
        let mut info = sys::AMediaCodecBufferInfo { offset: 0, size: 0, presentationTimeUs: 0, flags: 0 };
        // SAFETY: the codec is started.
        let index = unsafe { sys::AMediaCodec_dequeueOutputBuffer(self.raw.as_ptr(), &mut info, wait_us) };
        match index {
            i if i >= 0 => {
                let mut size = 0usize;
                // SAFETY: the buffer of a dequeued output index stays valid until it is released.
                let data = unsafe { sys::AMediaCodec_getOutputBuffer(self.raw.as_ptr(), i as usize, &mut size) };
                let end = info.flags & sys::AMEDIACODEC_BUFFER_FLAG_END_OF_STREAM as u32 != 0;
                let (offset, length) = (info.offset.max(0) as usize, info.size.max(0) as usize);
                let bytes = if data.is_null() || offset + length > size { &[][..] } else { unsafe { std::slice::from_raw_parts(data.add(offset), length) } };
                Ok(Output::Buffer { index: i as usize, bytes, end })
            }
            i if i == sys::AMEDIACODEC_INFO_OUTPUT_FORMAT_CHANGED as isize => Ok(Output::Format),
            i if i == sys::AMEDIACODEC_INFO_TRY_AGAIN_LATER as isize || i == sys::AMEDIACODEC_INFO_OUTPUT_BUFFERS_CHANGED as isize => Ok(Output::Later),
            other => Err(AudioError::Decode(format!("the decoder failed ({other})"))),
        }
    }

    fn release(&self, index: usize) {
        // SAFETY: a dequeued output index, released once.
        unsafe { sys::AMediaCodec_releaseOutputBuffer(self.raw.as_ptr(), index, false) };
    }

    fn output_format(&self) -> Result<MediaFormat, AudioError> {
        // SAFETY: a format the caller owns.
        NonNull::new(unsafe { sys::AMediaCodec_getOutputFormat(self.raw.as_ptr()) }).map(MediaFormat).ok_or_else(|| AudioError::Decode("the decoder has no output format".into()))
    }
}

impl Drop for Codec {
    fn drop(&mut self) {
        // SAFETY: stopped and deleted once.
        unsafe {
            sys::AMediaCodec_stop(self.raw.as_ptr());
            sys::AMediaCodec_delete(self.raw.as_ptr());
        }
    }
}
