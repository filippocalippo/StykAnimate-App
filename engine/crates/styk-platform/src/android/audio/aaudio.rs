//! The AAudio stream, the output's device thread and the clock AAudio's timestamps are on.
//!
//! The stream is opened as the renderer wants it (48 kHz, stereo, float, shared, low latency, for media) and written from a
//! thread of ours with AAudio's blocking write: the stream driver's model (how much is queued, write the free part,
//! where the device is) maps onto AAudio's frame counters one to one, which its data callback would not. The thread runs
//! at Android's audio priority when the system allows it, wakes every few milliseconds while a stream runs and sleeps
//! while none does. Only AAudio functions of API 26 are linked; the two of API 28 (usage and content type) are looked up
//! when the stream is opened, so the library loads on every supported version.

use std::ffi::{c_int, c_void, CStr};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use ndk_sys as sys;
use styk_services::audio::driver::StreamDriver;
use styk_services::audio::{AudioError, AudioOutput, HostClock, OutputInfo, Path, RenderSource, StreamClock, StreamControl, RATE};

use super::endpoint::{AaudioEndpoint, Opener, Samples, State, Stream, StreamError};

/// What the device queue holds: 30 ms, rounded up to whole bursts. The thread is an ordinary one (not AAudio's callback
/// thread), so it keeps enough queued to ride out a late wake, and the clock reports the latency it adds.
const TARGET_BUFFER_FRAMES: u32 = 1440;
/// How often the thread looks at a running stream: at most this long, at least 2 ms.
const MAX_WAKE: Duration = Duration::from_millis(5);
const MIN_WAKE: Duration = Duration::from_millis(2);
/// `THREAD_PRIORITY_AUDIO` of `android.os.Process`.
const AUDIO_PRIORITY: c_int = -16;

unsafe extern "C" {
    fn setpriority(which: c_int, who: u32, priority: c_int) -> c_int;
}

/// `CLOCK_MONOTONIC`, the base of AAudio's timestamps and of Android's input event times.
#[derive(Clone, Copy, Debug, Default)]
pub struct MonotonicClock;

impl HostClock for MonotonicClock {
    fn now_ns(&self) -> u64 {
        let mut time = sys::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: writes one timespec; CLOCK_MONOTONIC always exists.
        unsafe { sys::clock_gettime(sys::CLOCK_MONOTONIC as sys::clockid_t, &mut time) };
        time.tv_sec as u64 * 1_000_000_000 + time.tv_nsec as u64
    }
}

/// What a stream was opened with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub device_id: i32,
    /// AAudio granted the low-latency path (on most phones the MMAP path straight to the hardware's buffer).
    pub low_latency: bool,
    pub channels: u16,
    pub float: bool,
    /// Frames of one burst (what the device takes at a time), of the queue the stream keeps, and of what it could keep.
    pub burst: u32,
    pub buffer: u32,
    pub capacity: u32,
}

fn result(code: sys::aaudio_result_t) -> Result<(), StreamError> {
    match code {
        c if c >= 0 => Ok(()),
        sys::AAUDIO_ERROR_DISCONNECTED => Err(StreamError::Disconnected),
        sys::AAUDIO_ERROR_TIMEOUT => Err(StreamError::Timeout),
        c => Err(StreamError::Code(c)),
    }
}

fn text(code: sys::aaudio_result_t) -> String {
    // SAFETY: AAudio returns a static string for every code.
    let text = unsafe { sys::AAudio_convertResultToText(code) };
    if text.is_null() { format!("AAudio error {code}") } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned() }
}

/// One AAudio output stream. Closed when dropped.
pub struct AaudioStream {
    raw: NonNull<sys::AAudioStream>,
    opened: Opened,
    /// Set by a test to have the stream act as AAudio's disconnected stream does.
    disconnect: Arc<AtomicBool>,
}

// SAFETY: an AAudio stream may be used from any thread; this one is used from one thread at a time (the device thread).
unsafe impl Send for AaudioStream {}

impl AaudioStream {
    /// Opens the default output: 48 kHz, stereo, float, shared, low latency, for media.
    pub fn open() -> Result<AaudioStream, AudioError> {
        Self::open_with(Arc::new(AtomicBool::new(false)))
    }

    fn open_with(disconnect: Arc<AtomicBool>) -> Result<AaudioStream, AudioError> {
        type SetI32 = unsafe extern "C" fn(*mut sys::AAudioStreamBuilder, i32);
        static USAGE: OnceLock<Option<(SetI32, SetI32)>> = OnceLock::new();
        let usage = *USAGE.get_or_init(|| {
            let usage = crate::android::system_symbol(c"libaaudio.so", c"AAudioStreamBuilder_setUsage")?;
            let content = crate::android::system_symbol(c"libaaudio.so", c"AAudioStreamBuilder_setContentType")?;
            // SAFETY: both functions take a builder and an i32 (aaudio_usage_t, aaudio_content_type_t), since API 28.
            Some(unsafe { (std::mem::transmute::<*mut c_void, SetI32>(usage.as_ptr()), std::mem::transmute::<*mut c_void, SetI32>(content.as_ptr())) })
        });
        let mut builder: *mut sys::AAudioStreamBuilder = std::ptr::null_mut();
        // SAFETY: AAudio's builder calls, on a builder it made; it is deleted on every path below.
        unsafe {
            let code = sys::AAudio_createStreamBuilder(&mut builder);
            if code < 0 || builder.is_null() {
                return Err(AudioError::Unavailable(format!("AAudio could not make a stream builder: {}", text(code))));
            }
            sys::AAudioStreamBuilder_setDirection(builder, sys::AAUDIO_DIRECTION_OUTPUT as i32);
            sys::AAudioStreamBuilder_setSharingMode(builder, sys::AAUDIO_SHARING_MODE_SHARED as i32);
            sys::AAudioStreamBuilder_setPerformanceMode(builder, sys::AAUDIO_PERFORMANCE_MODE_LOW_LATENCY as i32);
            sys::AAudioStreamBuilder_setSampleRate(builder, RATE as i32);
            sys::AAudioStreamBuilder_setChannelCount(builder, 2);
            sys::AAudioStreamBuilder_setFormat(builder, sys::AAUDIO_FORMAT_PCM_FLOAT as i32);
            if let Some((set_usage, set_content)) = usage {
                set_usage(builder, sys::AAUDIO_USAGE_MEDIA as i32);
                set_content(builder, sys::AAUDIO_CONTENT_TYPE_MOVIE as i32);
            }
            let mut raw: *mut sys::AAudioStream = std::ptr::null_mut();
            let code = sys::AAudioStreamBuilder_openStream(builder, &mut raw);
            sys::AAudioStreamBuilder_delete(builder);
            let Some(raw) = NonNull::new(raw).filter(|_| code >= 0) else {
                return Err(AudioError::Unavailable(format!("There is no audio output: {}", text(code))));
            };
            let stream = raw.as_ptr();
            let rate = sys::AAudioStream_getSampleRate(stream);
            let format = sys::AAudioStream_getFormat(stream);
            let channels = sys::AAudioStream_getChannelCount(stream);
            let float = format == sys::AAUDIO_FORMAT_PCM_FLOAT as i32;
            if rate != RATE as i32 || !(float || format == sys::AAUDIO_FORMAT_PCM_I16 as i32) || !(1..=8).contains(&channels) {
                sys::AAudioStream_close(stream);
                return Err(AudioError::Unavailable(format!("The audio output opened at {rate} Hz, format {format}, {channels} channels")));
            }
            let burst = sys::AAudioStream_getFramesPerBurst(stream).max(1) as u32;
            let capacity = sys::AAudioStream_getBufferCapacityInFrames(stream).max(1) as u32;
            let wanted = TARGET_BUFFER_FRAMES.max(2 * burst).div_ceil(burst) * burst;
            sys::AAudioStream_setBufferSizeInFrames(stream, wanted.min(capacity) as i32);
            let buffer = sys::AAudioStream_getBufferSizeInFrames(stream).max(1) as u32;
            let opened = Opened {
                device_id: sys::AAudioStream_getDeviceId(stream),
                low_latency: sys::AAudioStream_getPerformanceMode(stream) == sys::AAUDIO_PERFORMANCE_MODE_LOW_LATENCY as i32,
                channels: channels as u16,
                float,
                burst,
                buffer,
                capacity,
            };
            disconnect.store(false, Ordering::SeqCst);
            Ok(AaudioStream { raw, opened, disconnect })
        }
    }

    pub fn opened(&self) -> &Opened {
        &self.opened
    }

    /// Underruns and overruns AAudio counted on this stream.
    pub fn xruns(&self) -> i32 {
        // SAFETY: the stream is open.
        unsafe { sys::AAudioStream_getXRunCount(self.raw.as_ptr()) }
    }

    fn gone(&self) -> bool {
        self.disconnect.load(Ordering::Relaxed)
    }

    fn ptr(&self) -> *mut sys::AAudioStream {
        self.raw.as_ptr()
    }
}

impl Drop for AaudioStream {
    fn drop(&mut self) {
        // SAFETY: closed once; nothing uses the stream afterwards.
        unsafe { sys::AAudioStream_close(self.raw.as_ptr()) };
    }
}

fn state_of(state: sys::aaudio_stream_state_t) -> State {
    match state as u32 {
        sys::AAUDIO_STREAM_STATE_OPEN => State::Open,
        sys::AAUDIO_STREAM_STATE_STARTING => State::Starting,
        sys::AAUDIO_STREAM_STATE_STARTED => State::Started,
        sys::AAUDIO_STREAM_STATE_PAUSING => State::Pausing,
        sys::AAUDIO_STREAM_STATE_PAUSED => State::Paused,
        sys::AAUDIO_STREAM_STATE_FLUSHING => State::Flushing,
        sys::AAUDIO_STREAM_STATE_FLUSHED => State::Flushed,
        sys::AAUDIO_STREAM_STATE_STOPPING => State::Stopping,
        sys::AAUDIO_STREAM_STATE_STOPPED => State::Stopped,
        sys::AAUDIO_STREAM_STATE_DISCONNECTED => State::Disconnected,
        _ => State::Other,
    }
}

fn state_code(state: State) -> sys::aaudio_stream_state_t {
    (match state {
        State::Open => sys::AAUDIO_STREAM_STATE_OPEN,
        State::Starting => sys::AAUDIO_STREAM_STATE_STARTING,
        State::Started => sys::AAUDIO_STREAM_STATE_STARTED,
        State::Pausing => sys::AAUDIO_STREAM_STATE_PAUSING,
        State::Paused => sys::AAUDIO_STREAM_STATE_PAUSED,
        State::Flushing => sys::AAUDIO_STREAM_STATE_FLUSHING,
        State::Flushed => sys::AAUDIO_STREAM_STATE_FLUSHED,
        State::Stopping => sys::AAUDIO_STREAM_STATE_STOPPING,
        State::Stopped => sys::AAUDIO_STREAM_STATE_STOPPED,
        State::Disconnected => sys::AAUDIO_STREAM_STATE_DISCONNECTED,
        State::Other => sys::AAUDIO_STREAM_STATE_UNKNOWN,
    }) as sys::aaudio_stream_state_t
}

impl Stream for AaudioStream {
    fn buffer_frames(&self) -> u32 {
        self.opened.buffer
    }

    fn channels(&self) -> u16 {
        self.opened.channels
    }

    fn is_float(&self) -> bool {
        self.opened.float
    }

    fn state(&mut self) -> State {
        if self.gone() {
            return State::Disconnected;
        }
        // SAFETY: the stream is open.
        state_of(unsafe { sys::AAudioStream_getState(self.ptr()) })
    }

    fn frames_written(&mut self) -> i64 {
        // SAFETY: the stream is open.
        unsafe { sys::AAudioStream_getFramesWritten(self.ptr()) }
    }

    fn frames_read(&mut self) -> i64 {
        // SAFETY: the stream is open.
        unsafe { sys::AAudioStream_getFramesRead(self.ptr()) }
    }

    fn timestamp(&mut self) -> Result<Option<(i64, i64)>, StreamError> {
        if self.gone() {
            return Err(StreamError::Disconnected);
        }
        let (mut frame, mut time) = (0i64, 0i64);
        // SAFETY: writes two i64 on success.
        let code = unsafe { sys::AAudioStream_getTimestamp(self.ptr(), sys::CLOCK_MONOTONIC as sys::clockid_t, &mut frame, &mut time) };
        match code {
            c if c >= 0 => Ok(Some((frame, time))),
            // Not started, or started a moment ago: not an error (AAudio's own words).
            sys::AAUDIO_ERROR_INVALID_STATE => Ok(None),
            c => result(c).map(|_| None),
        }
    }

    fn write(&mut self, samples: Samples, frames: u32, timeout_ns: i64) -> Result<u32, StreamError> {
        if self.gone() {
            return Err(StreamError::Disconnected);
        }
        let channels = self.opened.channels as usize;
        let data: *const c_void = match samples {
            Samples::F32(s) => {
                assert!(s.len() >= frames as usize * channels && self.opened.float);
                s.as_ptr().cast()
            }
            Samples::I16(s) => {
                assert!(s.len() >= frames as usize * channels && !self.opened.float);
                s.as_ptr().cast()
            }
        };
        // SAFETY: `data` holds `frames` frames of the stream's format (checked above).
        let code = unsafe { sys::AAudioStream_write(self.ptr(), data, frames as i32, timeout_ns) };
        result(code).map(|_| code as u32)
    }

    fn request_start(&mut self) -> Result<(), StreamError> {
        if self.gone() {
            return Err(StreamError::Disconnected);
        }
        // SAFETY: the stream is open.
        result(unsafe { sys::AAudioStream_requestStart(self.ptr()) })
    }

    fn request_pause(&mut self) -> Result<(), StreamError> {
        if self.gone() {
            return Err(StreamError::Disconnected);
        }
        // SAFETY: the stream is open.
        result(unsafe { sys::AAudioStream_requestPause(self.ptr()) })
    }

    fn request_flush(&mut self) -> Result<(), StreamError> {
        if self.gone() {
            return Err(StreamError::Disconnected);
        }
        // SAFETY: the stream is open.
        result(unsafe { sys::AAudioStream_requestFlush(self.ptr()) })
    }

    fn wait_for_change(&mut self, from: State, timeout_ns: i64) -> Result<State, StreamError> {
        let mut next = state_code(from);
        // SAFETY: writes one state.
        result(unsafe { sys::AAudioStream_waitForStateChange(self.ptr(), state_code(from), &mut next, timeout_ns) })?;
        Ok(state_of(next))
    }
}

/// Opens AAudio streams for the endpoint, all sharing the test's disconnect switch.
pub struct AaudioOpener {
    disconnect: Arc<AtomicBool>,
    opened: Arc<Shared>,
}

impl Opener for AaudioOpener {
    type Stream = AaudioStream;
    fn open(&mut self) -> Result<AaudioStream, AudioError> {
        let stream = AaudioStream::open_with(self.disconnect.clone())?;
        self.opened.streams.fetch_add(1, Ordering::Relaxed);
        Ok(stream)
    }
}

/// What the device thread publishes for the rest of the process (atomics: it never locks).
#[derive(Default)]
struct Shared {
    streams: AtomicU64,
    replacements: AtomicU64,
    timestamp_fallbacks: AtomicU64,
    xruns: AtomicI32,
    audio_priority: AtomicBool,
}

/// Counters of the output, for tests and diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputCounters {
    /// Streams opened in all (the first, and one per replacement).
    pub streams: u64,
    pub replacements: u64,
    pub timestamp_fallbacks: u64,
    /// AAudio's count of underruns on the current stream.
    pub xruns: i32,
    /// Whether the device thread runs at Android's audio priority.
    pub audio_priority: bool,
}

/// The Android output: an AAudio stream run by [`StreamDriver`] on a thread of its own.
pub struct AaudioOutput {
    control: Arc<StreamControl>,
    clock: Arc<StreamClock>,
    thread: Option<JoinHandle<()>>,
    shared: Arc<Shared>,
    disconnect: Arc<AtomicBool>,
    opened: Option<Opened>,
}

impl AaudioOutput {
    pub fn new() -> Result<AaudioOutput, AudioError> {
        Ok(AaudioOutput { control: StreamControl::new(), clock: StreamClock::new(), thread: None, shared: Arc::default(), disconnect: Arc::new(AtomicBool::new(false)), opened: None })
    }

    /// The first stream as it was opened.
    pub fn opened(&self) -> Option<&Opened> {
        self.opened.as_ref()
    }

    pub fn counters(&self) -> OutputCounters {
        let s = &self.shared;
        OutputCounters {
            streams: s.streams.load(Ordering::Relaxed),
            replacements: s.replacements.load(Ordering::Relaxed),
            timestamp_fallbacks: s.timestamp_fallbacks.load(Ordering::Relaxed),
            xruns: s.xruns.load(Ordering::Relaxed),
            audio_priority: s.audio_priority.load(Ordering::Relaxed),
        }
    }

    /// Has the current stream act as a disconnected one from its next call (what AAudio does when headphones are pulled or
    /// a call takes the route): the device thread then replaces it as it would a real one. For tests, which cannot pull a
    /// cable.
    pub fn simulate_disconnect(&self) {
        self.disconnect.store(true, Ordering::SeqCst);
        self.control.wake();
    }
}

fn run(source: Box<dyn RenderSource>, clock: Arc<StreamClock>, control: Arc<StreamControl>, shared: Arc<Shared>, disconnect: Arc<AtomicBool>, opened: std::sync::mpsc::Sender<Result<Opened, AudioError>>) {
    // SAFETY: plain system calls on this thread's own id.
    let raised = unsafe { setpriority(0, sys::gettid() as u32, AUDIO_PRIORITY) } == 0;
    shared.audio_priority.store(raised, Ordering::Relaxed);
    let opener = AaudioOpener { disconnect, opened: shared.clone() };
    let mut endpoint = match AaudioEndpoint::open(opener, Arc::new(MonotonicClock)) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            let _ = opened.send(Err(error));
            return;
        }
    };
    let first = endpoint.stream().opened().clone();
    let wake = Duration::from_nanos(first.burst as u64 * 1_000_000_000 / RATE as u64).clamp(MIN_WAKE, MAX_WAKE);
    let _ = opened.send(Ok(first));
    let mut driver = StreamDriver::new(source, clock, control.clone());
    while !control.is_shutdown() {
        if driver.is_running() {
            std::thread::park_timeout(wake);
        } else {
            std::thread::park();
        }
        if control.is_shutdown() {
            break;
        }
        if driver.wake(&mut endpoint).is_err() {
            // No stream could be opened again (or the device failed otherwise): the transport reports the loss.
            control.mark_lost();
            break;
        }
        let counters = endpoint.counters();
        shared.replacements.store(counters.replacements, Ordering::Relaxed);
        shared.timestamp_fallbacks.store(counters.timestamp_fallbacks, Ordering::Relaxed);
        shared.xruns.store(endpoint.stream().xruns(), Ordering::Relaxed);
    }
    // The stream closes with the endpoint, on this thread; whatever the renderer holds leaves for the closer.
    drop(endpoint);
    driver.retire();
}

impl AudioOutput for AaudioOutput {
    fn open(&mut self, source: Box<dyn RenderSource>) -> Result<OutputInfo, AudioError> {
        if self.thread.is_some() {
            return Err(AudioError::Device("the output is already open".into()));
        }
        let (sender, receiver) = channel();
        let (clock, control, shared, disconnect) = (self.clock.clone(), self.control.clone(), self.shared.clone(), self.disconnect.clone());
        let thread = std::thread::Builder::new().name("styk audio output".into()).spawn(move || run(source, clock, control, shared, disconnect, sender)).map_err(|e| AudioError::Device(e.to_string()))?;
        match receiver.recv() {
            Ok(Ok(opened)) => {
                let waker = thread.thread().clone();
                self.control.set_waker(move || waker.unpark());
                self.thread = Some(thread);
                let info = OutputInfo {
                    device_name: format!("AAudio device {}{}", opened.device_id, if opened.low_latency { ", low latency" } else { "" }),
                    // The system converts to the device's rate and layout.
                    path: Path::Converted,
                    endpoint_rate: RATE,
                    endpoint_channels: opened.channels,
                    period_frames: opened.burst,
                    buffer_frames: opened.buffer,
                    stream_latency_ns: opened.buffer as u64 * 1_000_000_000 / RATE as u64,
                };
                self.opened = Some(opened);
                Ok(info)
            }
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err(AudioError::Device("the audio output thread ended while opening".into())),
        }
    }

    fn clock(&self) -> Arc<StreamClock> {
        self.clock.clone()
    }

    fn control(&self) -> Arc<StreamControl> {
        self.control.clone()
    }

    fn close(&mut self) {
        self.control.shutdown();
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

impl Drop for AaudioOutput {
    fn drop(&mut self) {
        self.close();
    }
}
