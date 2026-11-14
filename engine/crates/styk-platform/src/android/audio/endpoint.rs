//! The device side of the stream driver on an AAudio stream: what the driver's [`Endpoint`] asks, answered from AAudio's
//! frame counters and timestamps, and a disconnected stream replaced by a new one.
//!
//! The driver (`styk_services::audio::driver`) wants an epoch that starts at every `stop_and_reset` with nothing queued and
//! the position at 0. AAudio counts frames from the stream's creation and never resets them: a reset here is a pause and a
//! flush (which discards what is queued and advances the frames read to the frames written), and the epoch's origin is the
//! frames written at that moment. The position the clock reads is the frame AAudio says was presented at a time of
//! `CLOCK_MONOTONIC` (`AAudioStream_getTimestamp`), so the output's latency, Bluetooth's included, is in it.
//!
//! **A disconnected stream** (headphones pulled or plugged, a Bluetooth device, a call taking the route) answers
//! `AAUDIO_ERROR_DISCONNECTED` and never plays again. Windows ends its output on a lost device; on a phone the route changes
//! all the time, so this endpoint closes the stream and opens one on the new default device in the middle of whatever call
//! found it out. When frames of the running epoch were queued in the stream that went away, how much of them was heard is
//! not known: the endpoint then reports the position as one frame past what was written, which is the driver's own case of
//! a device that ran dry (`docs/native/audio.md`, "Underruns"), and the driver flushes and anchors a new epoch where the
//! renderer is. A block whose submission found the stream gone is written into the new one and handed back to the renderer
//! by the driver, so the change of device skips at most what was queued in the old one. Only when no stream can be
//! opened is it the device loss the transport reports.
//!
//! Plain Rust over the [`Stream`] trait: `aaudio.rs` is the real stream, and the tests here run the real driver on a
//! simulated one.

use std::sync::Arc;

use styk_services::audio::convert::map_channels;
use styk_services::audio::driver::Endpoint;
use styk_services::audio::{AudioError, HostClock, RATE};

/// A stream's state, as AAudio names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    Starting,
    Started,
    Pausing,
    Paused,
    Flushing,
    Flushed,
    Stopping,
    Stopped,
    Disconnected,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamError {
    /// `AAUDIO_ERROR_DISCONNECTED`: the stream is gone for good.
    Disconnected,
    /// `AAUDIO_ERROR_TIMEOUT`, or a state that did not come within the time allowed.
    Timeout,
    /// Any other `aaudio_result_t`.
    Code(i32),
}

/// Samples in the stream's own format.
pub enum Samples<'a> {
    F32(&'a [f32]),
    I16(&'a [i16]),
}

/// What the endpoint needs of an AAudio stream. Every call happens on the device thread.
pub trait Stream {
    /// `AAudioStream_getBufferSizeInFrames`: what may be queued.
    fn buffer_frames(&self) -> u32;
    fn channels(&self) -> u16;
    /// Whether the stream takes float samples (asked for) rather than 16-bit.
    fn is_float(&self) -> bool;
    fn state(&mut self) -> State;
    fn frames_written(&mut self) -> i64;
    fn frames_read(&mut self) -> i64;
    /// The frame presented and the `CLOCK_MONOTONIC` time it was presented at; `None` while the stream has none
    /// (`AAUDIO_ERROR_INVALID_STATE`: not started, or started a moment ago).
    fn timestamp(&mut self) -> Result<Option<(i64, i64)>, StreamError>;
    /// Writes up to `frames` frames, waiting at most `timeout_ns` for room: the frames written.
    fn write(&mut self, samples: Samples, frames: u32, timeout_ns: i64) -> Result<u32, StreamError>;
    fn request_start(&mut self) -> Result<(), StreamError>;
    fn request_pause(&mut self) -> Result<(), StreamError>;
    fn request_flush(&mut self) -> Result<(), StreamError>;
    /// Waits until the state is no longer `from`, at most `timeout_ns`, and answers the state then.
    fn wait_for_change(&mut self, from: State, timeout_ns: i64) -> Result<State, StreamError>;
}

/// Opens a stream on the default output device: 48 kHz, stereo, float, shared.
pub trait Opener {
    type Stream: Stream;
    fn open(&mut self) -> Result<Self::Stream, AudioError>;
}

/// How long a started stream may go without a timestamp before the frames read stand in for it (some devices give none
/// for a while after start; one that never gives any must not hold the picture for ever).
pub const TIMESTAMP_GRACE_NS: u64 = 500_000_000;
/// A pause or a flush takes effect within this.
const STATE_TIMEOUT_NS: i64 = 200_000_000;
/// A write waits at most this long for room.
const WRITE_TIMEOUT_NS: i64 = 100_000_000;
/// Opening the new device right after a route change can fail while the system switches: tried this often.
const OPEN_ATTEMPTS: u32 = 4;
const OPEN_RETRY: std::time::Duration = std::time::Duration::from_millis(50);

/// What happened to the endpoint, for tests and diagnostics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Streams replaced because they were disconnected or stopped answering.
    pub replacements: u64,
    /// Positions read from the frames read because no timestamp came within the grace.
    pub timestamp_fallbacks: u64,
}

pub struct AaudioEndpoint<O: Opener> {
    opener: O,
    stream: O::Stream,
    host: Arc<dyn HostClock>,
    /// The stream's frames written when the epoch began.
    origin: i64,
    /// Frames the driver wrote in this epoch (it counts the same).
    written: u64,
    /// The host time the epoch's stream was started, once it was.
    started_at: Option<u64>,
    /// The stream was replaced while frames of this epoch were queued in the old one: the driver must anchor afresh.
    replaced: bool,
    /// The block as the renderer fills it (stereo float), and its conversion when the stream takes another format.
    block: Vec<f32>,
    converted_f32: Vec<f32>,
    converted_i16: Vec<i16>,
    counters: Counters,
}

impl<O: Opener> AaudioEndpoint<O> {
    /// Opens the first stream.
    pub fn open(mut opener: O, host: Arc<dyn HostClock>) -> Result<AaudioEndpoint<O>, AudioError> {
        let mut stream = opener.open()?;
        let origin = stream.frames_written();
        let mut endpoint = AaudioEndpoint { opener, stream, host, origin, written: 0, started_at: None, replaced: false, block: Vec::new(), converted_f32: Vec::new(), converted_i16: Vec::new(), counters: Counters::default() };
        endpoint.size_buffers();
        Ok(endpoint)
    }

    pub fn stream(&mut self) -> &mut O::Stream {
        &mut self.stream
    }

    pub fn counters(&self) -> Counters {
        self.counters
    }

    /// The buffers for a block of the stream's size, allocated when a stream is opened (never per block) and never shrunk,
    /// so a block filled for the stream that went away still fits.
    fn size_buffers(&mut self) {
        let frames = self.stream.buffer_frames() as usize;
        let channels = self.stream.channels().max(1) as usize;
        let grow = |buffer: &mut Vec<_>, len: usize| {
            if buffer.len() < len {
                buffer.resize(len, Default::default());
            }
        };
        grow(&mut self.block, frames * 2);
        if channels != 2 {
            grow(&mut self.converted_f32, frames * channels);
        }
        if !self.stream.is_float() {
            let mut i16s = std::mem::take(&mut self.converted_i16);
            if i16s.len() < frames * channels {
                i16s.resize(frames * channels, 0);
            }
            self.converted_i16 = i16s;
        }
    }

    /// Closes the stream that went away and opens one on the device the system routes to now.
    fn replace(&mut self) -> Result<(), AudioError> {
        let was_started = self.started_at.is_some();
        let mut attempt = 0;
        let stream = loop {
            match self.opener.open() {
                Ok(stream) => break stream,
                Err(_) if attempt + 1 < OPEN_ATTEMPTS => {
                    attempt += 1;
                    std::thread::sleep(OPEN_RETRY);
                }
                // Nothing can be opened: the device is lost, as on Windows.
                Err(_) => return Err(AudioError::DeviceLost),
            }
        };
        // The old stream is closed here (its drop), on this thread.
        self.stream = stream;
        self.origin = self.stream.frames_written();
        self.counters.replacements += 1;
        self.size_buffers();
        if self.written > 0 {
            self.replaced = true;
        }
        if was_started {
            self.stream.request_start().map_err(raw)?;
            self.started_at = Some(self.host.now_ns());
        }
        Ok(())
    }

    /// Replaces the stream when it reports itself disconnected.
    fn check(&mut self) -> Result<(), AudioError> {
        if self.stream.state() == State::Disconnected {
            self.replace()?;
        }
        Ok(())
    }

    /// Waits for a requested state, through the transient one.
    fn settle(&mut self, transient: State, wanted: State) -> Result<(), StreamError> {
        let deadline = self.host.now_ns() + STATE_TIMEOUT_NS as u64;
        let mut state = self.stream.state();
        while state == transient {
            let left = deadline.saturating_sub(self.host.now_ns()) as i64;
            if left <= 0 {
                return Err(StreamError::Timeout);
            }
            state = self.stream.wait_for_change(transient, left)?;
        }
        match state {
            s if s == wanted => Ok(()),
            State::Disconnected => Err(StreamError::Disconnected),
            _ => Err(StreamError::Timeout),
        }
    }

    /// Pauses and flushes: nothing queued, nothing playing.
    fn reset_stream(&mut self) -> Result<(), StreamError> {
        match self.stream.state() {
            State::Disconnected => return Err(StreamError::Disconnected),
            State::Starting | State::Started => {
                self.stream.request_pause()?;
                self.settle(State::Pausing, State::Paused)?;
            }
            State::Pausing => self.settle(State::Pausing, State::Paused)?,
            State::Stopping => self.settle(State::Stopping, State::Stopped)?,
            State::Flushing => self.settle(State::Flushing, State::Flushed)?,
            _ => {}
        }
        self.stream.request_flush()?;
        self.settle(State::Flushing, State::Flushed)
    }

    /// Writes the converted block, all of it, into the current stream.
    fn submit(&mut self, frames: u32) -> Result<(), StreamError> {
        let channels = self.stream.channels().max(1);
        let stereo = &self.block[..frames as usize * 2];
        let samples = if self.stream.is_float() {
            if channels == 2 {
                Samples::F32(stereo)
            } else {
                let out = &mut self.converted_f32[..frames as usize * channels as usize];
                map_channels(stereo, out, channels, 0);
                Samples::F32(out)
            }
        } else {
            let out = &mut self.converted_i16[..frames as usize * channels as usize];
            if channels == 2 {
                for (o, s) in out.iter_mut().zip(stereo) {
                    *o = (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                }
            } else {
                let mapped = &mut self.converted_f32[..frames as usize * channels as usize];
                map_channels(stereo, mapped, channels, 0);
                for (o, s) in out.iter_mut().zip(mapped.iter()) {
                    *o = (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                }
            }
            Samples::I16(out)
        };
        let per_frame = channels as usize;
        let deadline = self.host.now_ns() + WRITE_TIMEOUT_NS as u64;
        let (mut done, mut stalls) = (0u32, 0);
        while done < frames {
            let rest = match &samples {
                Samples::F32(s) => Samples::F32(&s[done as usize * per_frame..]),
                Samples::I16(s) => Samples::I16(&s[done as usize * per_frame..]),
            };
            let left = deadline.saturating_sub(self.host.now_ns()) as i64;
            // AAudio waits up to the time left for room; a write that took nothing twice, or past the deadline, is a stall.
            let wrote = self.stream.write(rest, frames - done, left.max(0))?.min(frames - done);
            done += wrote;
            if wrote == 0 {
                stalls += 1;
                if stalls > 2 || left <= 0 {
                    return Err(StreamError::Timeout);
                }
            }
        }
        Ok(())
    }
}

fn raw(error: StreamError) -> AudioError {
    match error {
        StreamError::Disconnected => AudioError::DeviceLost,
        StreamError::Timeout => AudioError::Hresult(-885),
        StreamError::Code(code) => AudioError::Hresult(code),
    }
}

impl<O: Opener> Endpoint for AaudioEndpoint<O> {
    fn buffer_frames(&self) -> u32 {
        self.stream.buffer_frames()
    }

    fn frequency(&self) -> u64 {
        RATE as u64
    }

    fn padding(&mut self) -> Result<u32, AudioError> {
        self.check()?;
        if self.replaced {
            return Ok(0);
        }
        let queued = self.stream.frames_written() - self.stream.frames_read();
        Ok(queued.clamp(0, self.stream.buffer_frames() as i64) as u32)
    }

    fn write(&mut self, frames: u32, fill: &mut dyn FnMut(&mut [f32]) -> bool) -> Result<u64, AudioError> {
        // The driver asks at most the buffer's size; the block holds that much of every stream opened so far.
        let block = &mut self.block[..frames as usize * 2];
        if !fill(block) {
            block.fill(0.0);
        }
        let submitted = self.host.now_ns();
        match self.submit(frames) {
            Ok(()) => {}
            // The stream went away, or stopped taking frames: the block goes into a new one. If the new one cannot hold it
            // all, what it holds plays and the driver anchors anew, as for any block the device did not get whole.
            Err(StreamError::Disconnected | StreamError::Timeout) => {
                self.replace()?;
                let fits = frames.min(self.stream.buffer_frames());
                self.submit(fits).map_err(raw)?;
                if fits < frames {
                    self.replaced = true;
                }
            }
            Err(error) => return Err(raw(error)),
        }
        self.written += frames as u64;
        Ok(submitted)
    }

    fn position(&mut self) -> Result<(u64, u64), AudioError> {
        let now = self.host.now_ns();
        self.check()?;
        if !self.replaced {
            let Some(started) = self.started_at else { return Ok((0, now)) };
            match self.stream.timestamp() {
                Ok(Some((frame, ns))) if ns > 0 => return Ok(((frame - self.origin).max(0) as u64, ns as u64)),
                Ok(_) if now.saturating_sub(started) < TIMESTAMP_GRACE_NS => return Ok((0, now)),
                Ok(_) => {
                    // No timestamp: the frames the device took, less what it may still hold, so the picture lags rather
                    // than leads.
                    self.counters.timestamp_fallbacks += 1;
                    let read = self.stream.frames_read() - self.origin - self.stream.buffer_frames() as i64;
                    return Ok((read.max(0) as u64, now));
                }
                Err(StreamError::Disconnected) => self.replace()?,
                Err(error) => return Err(raw(error)),
            }
        }
        // The epoch's frames were queued in a stream that went away: one frame past what was written, which the driver
        // takes for a device that ran dry and anchors anew.
        Ok(if self.replaced { (self.written + 1, now) } else { (0, now) })
    }

    fn start(&mut self) -> Result<(), AudioError> {
        match self.stream.request_start() {
            Ok(()) => {}
            Err(StreamError::Disconnected) => {
                self.replace()?;
                self.stream.request_start().map_err(raw)?;
            }
            Err(error) => return Err(raw(error)),
        }
        self.started_at = Some(self.host.now_ns());
        Ok(())
    }

    fn stop_and_reset(&mut self) -> Result<(), AudioError> {
        self.started_at = None;
        if self.reset_stream().is_err() {
            // Disconnected, or it did not pause or flush in time: a stream that cannot be reset is replaced by a fresh one.
            self.replace()?;
        }
        self.origin = self.stream.frames_written();
        self.written = 0;
        self.replaced = false;
        Ok(())
    }
}

/// A simulated AAudio stream with a clock the test owns, for the driver's contract on the desktop.
#[cfg(test)]
pub(crate) mod sim {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    /// The test's control of every stream its opener made.
    #[derive(Default)]
    pub struct World {
        pub now_ns: AtomicU64,
        pub inner: Mutex<WorldState>,
    }

    #[derive(Default)]
    pub struct WorldState {
        /// Streams opened so far, and whether the next opens fail.
        pub opened: u32,
        pub failing_opens: u32,
        /// The current stream's device is unplugged: it reports itself disconnected from now on.
        pub disconnect: bool,
        /// Timestamps begin this long after a start (and never when `None`).
        pub timestamp_after_ns: Option<u64>,
        /// Frames presented after a start take this long to reach the speaker.
        pub latency_ns: u64,
        /// Every frame presented, in order, per stream: the truth the clock is held to.
        pub presented: Vec<Vec<f32>>,
    }

    impl World {
        pub fn new() -> Arc<World> {
            let world = Arc::new(World::default());
            {
                let mut w = world.inner.lock().unwrap();
                w.timestamp_after_ns = Some(5_000_000);
                w.latency_ns = 20_000_000;
            }
            world
        }
        pub fn now(&self) -> u64 {
            self.now_ns.load(Ordering::SeqCst)
        }
    }

    pub struct Host(pub Arc<World>);
    impl HostClock for Host {
        fn now_ns(&self) -> u64 {
            self.0.now()
        }
    }

    pub struct SimStream {
        world: Arc<World>,
        index: usize,
        buffer: u32,
        state: State,
        written: i64,
        read: i64,
        /// The stream's frames (stereo), from frame `read`.
        queue: std::collections::VecDeque<[f32; 2]>,
        started_at: u64,
        synced_ns: u64,
        carry: f64,
    }

    impl SimStream {
        /// Plays the stream forward to the world's time.
        fn sync(&mut self) {
            let now = self.world.now();
            let elapsed = now.saturating_sub(self.synced_ns);
            self.synced_ns = now;
            if self.state != State::Started {
                return;
            }
            let frames = elapsed as f64 * RATE as f64 / 1e9 + self.carry;
            let whole = frames.floor();
            self.carry = frames - whole;
            let mut world = self.world.inner.lock().unwrap();
            for _ in 0..whole as u64 {
                if let Some(frame) = self.queue.pop_front() {
                    self.read += 1;
                    world.presented[self.index].extend_from_slice(&frame);
                } else {
                    // Starved: silence that counts in no frame counter.
                    world.presented[self.index].extend_from_slice(&[0.0, 0.0]);
                }
            }
        }
        fn gone(&self) -> bool {
            let world = self.world.inner.lock().unwrap();
            self.state == State::Disconnected || world.disconnect && self.index + 1 == world.opened as usize
        }
    }

    impl Stream for SimStream {
        fn buffer_frames(&self) -> u32 {
            self.buffer
        }
        fn channels(&self) -> u16 {
            2
        }
        fn is_float(&self) -> bool {
            true
        }
        fn state(&mut self) -> State {
            self.sync();
            if self.gone() {
                self.state = State::Disconnected;
            }
            self.state
        }
        fn frames_written(&mut self) -> i64 {
            self.written
        }
        fn frames_read(&mut self) -> i64 {
            self.sync();
            self.read
        }
        fn timestamp(&mut self) -> Result<Option<(i64, i64)>, StreamError> {
            if self.state() == State::Disconnected {
                return Err(StreamError::Disconnected);
            }
            if self.state != State::Started {
                return Ok(None);
            }
            let (after, latency) = {
                let w = self.world.inner.lock().unwrap();
                (w.timestamp_after_ns, w.latency_ns)
            };
            let now = self.world.now();
            match after {
                Some(after) if now >= self.started_at + after + latency => {
                    // The frame read `latency` ago is the one being heard now.
                    let latency_frames = (latency as f64 * RATE as f64 / 1e9) as i64;
                    Ok(Some(((self.read - latency_frames).max(0), now as i64)))
                }
                _ => Ok(None),
            }
        }
        fn write(&mut self, samples: Samples, frames: u32, _timeout_ns: i64) -> Result<u32, StreamError> {
            if self.state() == State::Disconnected {
                return Err(StreamError::Disconnected);
            }
            let Samples::F32(data) = samples else { panic!("the simulation takes float") };
            let room = (self.buffer as i64 - (self.written - self.read)).max(0) as u32;
            let n = frames.min(room);
            for i in 0..n as usize {
                self.queue.push_back([data[i * 2], data[i * 2 + 1]]);
            }
            self.written += n as i64;
            Ok(n)
        }
        fn request_start(&mut self) -> Result<(), StreamError> {
            if self.state() == State::Disconnected {
                return Err(StreamError::Disconnected);
            }
            self.state = State::Started;
            self.started_at = self.world.now();
            self.synced_ns = self.started_at;
            Ok(())
        }
        fn request_pause(&mut self) -> Result<(), StreamError> {
            if self.state() == State::Disconnected {
                return Err(StreamError::Disconnected);
            }
            self.state = State::Paused;
            Ok(())
        }
        fn request_flush(&mut self) -> Result<(), StreamError> {
            if self.state() == State::Disconnected {
                return Err(StreamError::Disconnected);
            }
            assert!(matches!(self.state, State::Open | State::Paused | State::Stopped | State::Flushed), "AAudio refuses a flush in {:?}", self.state);
            // What AAudio's two paths do (MMAP and AudioTrack): the discarded frames count as read.
            self.queue.clear();
            self.read = self.written;
            self.state = State::Flushed;
            Ok(())
        }
        fn wait_for_change(&mut self, _from: State, _timeout_ns: i64) -> Result<State, StreamError> {
            Ok(self.state())
        }
    }

    pub struct SimOpener {
        pub world: Arc<World>,
        pub buffer: u32,
    }

    impl Opener for SimOpener {
        type Stream = SimStream;
        fn open(&mut self) -> Result<SimStream, AudioError> {
            let mut w = self.world.inner.lock().unwrap();
            if w.failing_opens > 0 {
                w.failing_opens -= 1;
                return Err(AudioError::Unavailable("no output".into()));
            }
            w.opened += 1;
            w.disconnect = false;
            w.presented.push(Vec::new());
            let now = self.world.now();
            Ok(SimStream { world: self.world.clone(), index: w.opened as usize - 1, buffer: self.buffer, state: State::Open, written: 0, read: 0, queue: Default::default(), started_at: 0, synced_ns: now, carry: 0.0 })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sim::*;
    use super::*;
    use std::sync::atomic::Ordering;
    use styk_services::audio::driver::StreamDriver;
    use styk_services::audio::{Next, Reading, RenderResult, RenderSource, StreamClock, StreamControl};

    /// Plays project samples from 0: sample `n` is the value `n + 1` on the left (so what is heard tells which sample it is),
    /// and accepts a waiting restart (a seek) through `restart_at`.
    struct Counter {
        next: i64,
        generation: u64,
        seek: Arc<std::sync::Mutex<Option<i64>>>,
    }

    impl RenderSource for Counter {
        fn render(&mut self, out: &mut [f32]) -> RenderResult {
            if let Some(to) = self.seek.lock().unwrap().take() {
                self.next = to;
                self.generation += 1;
                return RenderResult { next: Next::Restart, generation: self.generation, playing_frames: 0, project_start: 0, held_at: 0 };
            }
            let frames = out.len() / 2;
            let start = self.next;
            for (i, frame) in out.chunks_exact_mut(2).enumerate() {
                frame[0] = (start + i as i64 + 1) as f32;
                frame[1] = 0.0;
            }
            self.next += frames as i64;
            RenderResult { next: Next::Continue, generation: self.generation, playing_frames: frames as u32, project_start: start, held_at: 0 }
        }
        fn poll(&mut self) -> RenderResult {
            if let Some(to) = self.seek.lock().unwrap().take() {
                self.next = to;
                self.generation += 1;
                return RenderResult { next: Next::Restart, generation: self.generation, playing_frames: 0, project_start: 0, held_at: 0 };
            }
            RenderResult { next: Next::Continue, generation: self.generation, playing_frames: 0, project_start: 0, held_at: 0 }
        }
        fn rewind(&mut self, frames: u32) {
            self.next -= frames as i64;
        }
        fn retire(&mut self) -> Box<dyn Send> {
            Box::new(())
        }
    }

    struct Rig {
        world: Arc<World>,
        endpoint: AaudioEndpoint<SimOpener>,
        driver: StreamDriver,
        clock: Arc<StreamClock>,
        control: Arc<StreamControl>,
        seek: Arc<std::sync::Mutex<Option<i64>>>,
        period_ns: u64,
    }

    impl Rig {
        fn new(world: Arc<World>) -> Rig {
            let endpoint = AaudioEndpoint::open(SimOpener { world: world.clone(), buffer: 1440 }, Arc::new(Host(world.clone()))).unwrap();
            let (clock, control) = (StreamClock::new(), StreamControl::new());
            let seek = Arc::new(std::sync::Mutex::new(None));
            let driver = StreamDriver::new(Box::new(Counter { next: 0, generation: 1, seek: seek.clone() }), clock.clone(), control.clone());
            Rig { world, endpoint, driver, clock, control, seek, period_ns: 5_000_000 }
        }
        /// Time passes; the device thread wakes every period.
        fn run_ms(&mut self, ms: u64) {
            let end = self.world.now() + ms * 1_000_000;
            while self.world.now() < end {
                self.world.now_ns.fetch_add(self.period_ns, Ordering::SeqCst);
                self.driver.wake(&mut self.endpoint).expect("the device thread keeps running");
            }
        }
        fn reading(&self) -> Reading {
            let state = self.clock.load().unwrap();
            state.reading(self.world.now(), state.generation)
        }
        /// The project sample the device plays now, from what was presented (the left channel is the sample + 1).
        fn heard_now(&self) -> Option<f64> {
            let w = self.world.inner.lock().unwrap();
            let latency_frames = (w.latency_ns as f64 * RATE as f64 / 1e9) as usize;
            let presented = w.presented.last()?;
            let frames = presented.len() / 2;
            let at = frames.checked_sub(latency_frames + 1)?;
            let value = presented[at * 2];
            (value > 0.0).then(|| value as f64 - 1.0)
        }
    }

    fn heard_and_read_agree(rig: &Rig, tolerance: f64) {
        let Reading::Running { sample, .. } = rig.reading() else { panic!("not running: {:?}", rig.reading()) };
        let heard = rig.heard_now().expect("sound is heard");
        assert!((sample - heard).abs() <= tolerance, "the clock reads {sample}, the speaker plays {heard}");
    }

    #[test]
    fn the_clock_follows_the_presented_frames_across_epochs() {
        let mut rig = Rig::new(World::new());
        rig.control.activate();
        rig.run_ms(10);
        // Before the first timestamp the clock holds at the start.
        assert!(matches!(rig.reading(), Reading::Starting), "{:?}", rig.reading());
        rig.run_ms(2000);
        heard_and_read_agree(&rig, 250.0);
        let Reading::Running { sample, .. } = rig.reading() else { panic!() };
        assert!((sample - 2.0 * 48_000.0).abs() < 48_000.0 * 0.05, "two seconds read as {sample}");
        // A seek: a new epoch on the same stream, after a pause and a flush whose frames counters do not restart.
        *rig.seek.lock().unwrap() = Some(480_000);
        rig.run_ms(500);
        heard_and_read_agree(&rig, 250.0);
        let Reading::Running { sample, .. } = rig.reading() else { panic!() };
        assert!(sample > 480_000.0 && sample < 480_000.0 + 0.5 * 48_000.0, "{sample}");
        assert_eq!(rig.endpoint.counters(), Counters::default());
        assert_eq!(rig.world.inner.lock().unwrap().opened, 1);
    }

    #[test]
    fn a_device_unplugged_while_playing_is_replaced_and_the_clock_is_exact_again() {
        let mut rig = Rig::new(World::new());
        rig.control.activate();
        rig.run_ms(1000);
        let before = rig.clock.load().unwrap().underruns;
        rig.world.inner.lock().unwrap().disconnect = true;
        rig.run_ms(300);
        assert_eq!(rig.world.inner.lock().unwrap().opened, 2, "a new stream was opened");
        assert_eq!(rig.endpoint.counters().replacements, 1);
        // The change of device is the driver's case of a dry device: counted once and anchored anew.
        assert_eq!(rig.clock.load().unwrap().underruns, before + 1);
        assert!(rig.driver.is_running());
        heard_and_read_agree(&rig, 250.0);
        // At most a buffer (30 ms) of sound was skipped by the change.
        let Reading::Running { sample, .. } = rig.reading() else { panic!() };
        let wall = rig.world.now() as f64 / 1e9 * 48_000.0;
        assert!(sample <= wall && sample > wall - 48_000.0 * 0.2, "read {sample} after {wall} frames of time");
    }

    #[test]
    fn a_device_unplugged_while_idle_is_replaced_when_playing_starts() {
        let mut rig = Rig::new(World::new());
        rig.world.inner.lock().unwrap().disconnect = true;
        rig.run_ms(100);
        assert_eq!(rig.world.inner.lock().unwrap().opened, 1, "nothing is opened while nothing plays");
        rig.control.activate();
        rig.run_ms(500);
        assert_eq!(rig.world.inner.lock().unwrap().opened, 2);
        heard_and_read_agree(&rig, 250.0);
        assert_eq!(rig.clock.load().unwrap().underruns, 0, "an idle stream had nothing queued: no gap to recover from");
    }

    #[test]
    fn no_device_at_all_is_the_loss_the_transport_reports() {
        let mut rig = Rig::new(World::new());
        rig.control.activate();
        rig.run_ms(200);
        {
            let mut w = rig.world.inner.lock().unwrap();
            w.disconnect = true;
            w.failing_opens = 100;
        }
        rig.world.now_ns.fetch_add(rig.period_ns, Ordering::SeqCst);
        assert_eq!(rig.driver.wake(&mut rig.endpoint), Err(AudioError::DeviceLost));
        // A route change that settles within the retries is not a loss.
        let mut rig = Rig::new(World::new());
        rig.control.activate();
        rig.run_ms(200);
        {
            let mut w = rig.world.inner.lock().unwrap();
            w.disconnect = true;
            w.failing_opens = 2;
        }
        rig.run_ms(200);
        assert_eq!(rig.endpoint.counters().replacements, 1);
        heard_and_read_agree(&rig, 250.0);
    }

    #[test]
    fn a_stream_that_never_gives_a_timestamp_still_moves_the_clock_but_never_ahead_of_the_sound() {
        let world = World::new();
        world.inner.lock().unwrap().timestamp_after_ns = None;
        let mut rig = Rig::new(world);
        rig.control.activate();
        rig.run_ms(400);
        assert!(matches!(rig.reading(), Reading::Starting), "held during the grace");
        rig.run_ms(1000);
        assert!(rig.endpoint.counters().timestamp_fallbacks > 0);
        let Reading::Running { sample, .. } = rig.reading() else { panic!("{:?}", rig.reading()) };
        let heard = rig.heard_now().unwrap();
        assert!(sample <= heard + 1.0, "the clock ({sample}) must not lead the sound ({heard})");
        assert!(sample > heard - 48_000.0 * 0.1, "and lags it by about a buffer: {sample} against {heard}");
    }
}
