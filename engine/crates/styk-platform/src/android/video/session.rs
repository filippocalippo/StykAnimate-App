//! One export running on the phone's media codecs.
//!
//! The producer draws a frame into a buffer of the session's pool and submits it; the session's encoder thread
//! (`styk-video`) converts it straight into the encoder's input buffer ([`crate::video::yuv`]), stamps it with its time
//! (`round(index × 10⁶ / fps)` microseconds, so a long export does not drift), and moves what the encoders give into the
//! muxer. The pool holds two buffers: one frame is drawn while the one before it is encoded, and no more are in flight.
//!
//! The sound arrives first, as the 48 kHz stereo mix (`VideoSession::write_audio`), and waits in the stage as `mix.f32`
//! (as the desktop keeps it); the encoder thread feeds it to the AAC or Opus encoder as the video advances, half a
//! second ahead, so the muxer receives both tracks interleaved and holds little.
//!
//! The file is written in the job's stage beside the destination (`video.mp4` or `video.webm`), never at the
//! destination: [`VideoSession::finish`] checks it and renames it over the destination; a failure or a cancel removes
//! the stage and leaves the destination as it was. A cancel is seen by the encoder thread within one 10 ms wait (every
//! wait on a codec has that timeout), wakes a producer waiting for a buffer, and stops a commit that has not crossed its
//! boundary.

use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use ndk_sys as sys;
use styk_services::video::{audio_bytes, Committed, Container, FrameBuf, FrameLayout, FramePool, Phase, Progress, VideoError, VideoRequest, VideoSession, AUDIO_RATE};
use styk_services::Cancel;

use super::media::{self, key, Codec, Format, Muxer, Output};
use crate::android::priming;
use crate::video::staging::{self, CommitError, Stage};
use crate::video::yuv::{self, Matrix, Planes};

/// Frame buffers in flight: one drawn while one is encoded.
pub(crate) const POOL: usize = 2;
/// Every wait on a codec ends within this, so a cancel is seen in time.
const WAIT_US: i64 = 10_000;
/// How far the sound is fed ahead of the frames.
const AUDIO_AHEAD_US: u64 = 500_000;
/// Samples (stereo pairs) per sound buffer: one AAC frame.
const AUDIO_CHUNK: usize = 1024;
/// The most bytes held for the muxer before both encoders have described their output.
const MAX_PENDING: usize = 64 << 20;

enum Message {
    Frame(FrameBuf),
    Finish,
    Stop,
}

/// What the encoder thread made.
struct Made {
    frames: u32,
}

/// What the encoder thread is given to start.
pub(crate) struct Encoders {
    pub video: Codec,
    pub planes: Planes,
    pub matrix: Matrix,
    pub audio: Option<Codec>,
    pub legacy_google_aac: bool,
    pub output: File,
    pub webm: bool,
}

pub(crate) struct Session {
    layout: FrameLayout,
    pool: FramePool,
    tx: Option<Sender<Message>>,
    worker: Option<JoinHandle<Result<Made, VideoError>>>,
    failure: Arc<Mutex<Option<VideoError>>>,
    output: PathBuf,
    destination: PathBuf,
    cancel: Cancel,
    progress: Arc<Progress>,
    submitted: u32,
    total_frames: u32,
    fps: f64,
    max_bytes: u64,
    audio: Option<(File, u64)>,
    wants_audio: bool,
    stage: Stage,
}

impl Session {
    #[allow(clippy::too_many_arguments)] // One export: the request, its layout, its encoders, where it goes, its cancel.
    pub(crate) fn start(request: &VideoRequest, layout: FrameLayout, encoders: Encoders, stage: Stage, output: PathBuf, destination: &Path, cancel: &Cancel) -> Result<Session, VideoError> {
        let pool = FramePool::new(POOL, layout.bytes, cancel);
        let (tx, rx) = mpsc::channel();
        {
            let tx = tx.clone();
            cancel.on_cancel(move || {
                let _ = tx.send(Message::Stop);
            });
        }
        let failure = Arc::new(Mutex::new(None));
        let progress = Arc::new(Progress::default());
        progress.set_phase(Phase::Preflight);
        let thread = Worker {
            rx,
            encoders: Some(encoders),
            mix: request.audio.then(|| stage.path("mix.f32")),
            frame: (layout.width, layout.height),
            fps: request.fps,
            total_frames: request.total_frames,
            audio_frames: audio_bytes(request.total_frames, request.fps) / 8,
            max_bytes: request.max_bytes,
            cancel: cancel.clone(),
            progress: progress.clone(),
            failure: failure.clone(),
        };
        let worker = std::thread::Builder::new().name("styk-video".into()).spawn(move || thread.run()).map_err(|e| VideoError::Unavailable(format!("The video encoder thread could not start: {e}")))?;
        Ok(Session {
            layout,
            pool,
            tx: Some(tx),
            worker: Some(worker),
            failure,
            output,
            destination: destination.to_path_buf(),
            cancel: cancel.clone(),
            progress,
            submitted: 0,
            total_frames: request.total_frames,
            fps: request.fps,
            max_bytes: request.max_bytes,
            audio: None,
            wants_audio: request.audio,
            stage,
        })
    }

    /// The whole mix was written, when the export has sound (as the desktop requires).
    fn check_mix(&self, message: &str) -> Result<(), VideoError> {
        if self.wants_audio && self.audio.as_ref().map(|(_, written)| *written) != Some(audio_bytes(self.total_frames, self.fps)) {
            return Err(VideoError::Io(message.into()));
        }
        Ok(())
    }

    fn check(&self) -> Result<(), VideoError> {
        if self.cancel.is_cancelled() {
            return Err(VideoError::Cancelled);
        }
        if let Some(error) = self.failure.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return Err(error);
        }
        Ok(())
    }

    /// Ends the encoder thread and waits for it: its codecs, muxer and file are closed when this returns.
    fn end_worker(&mut self) -> Option<Result<Made, VideoError>> {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Message::Stop);
        }
        self.worker.take().map(|worker| worker.join().unwrap_or_else(|_| Err(VideoError::Encoder("The video encoder thread failed.".into()))))
    }

    fn finish_inner(&mut self) -> Result<Committed, VideoError> {
        self.check()?;
        if self.submitted != self.total_frames {
            return Err(VideoError::Io("Send every video frame before finishing the export.".into()));
        }
        self.check_mix("Send the entire audio mix before finishing video export.")?;
        self.progress.set_phase(Phase::Finalizing);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Message::Finish);
        }
        let made = self.worker.take().map(|worker| worker.join().unwrap_or_else(|_| Err(VideoError::Encoder("The video encoder thread failed.".into())))).unwrap_or_else(|| Err(VideoError::Cancelled))?;
        if made.frames != self.total_frames {
            return Err(VideoError::Encoder(format!("Native video encoded {} of {} frames. The video may exceed its size limit.", made.frames, self.total_frames)));
        }
        let size = fs::metadata(&self.output).map_err(|e| VideoError::Io(e.to_string()))?.len();
        if size < 1 || size > self.max_bytes {
            return Err(VideoError::Encoder("Encoded video exceeds its size limit.".into()));
        }
        self.progress.set_phase(Phase::Committing);
        match staging::commit_gated(&self.output, &self.destination, &self.cancel, &|| {}) {
            Err(CommitError::Cancelled) => Err(VideoError::Cancelled),
            Ok(bytes) => {
                self.progress.set_phase(Phase::Done);
                Ok(Committed { path: self.destination.clone(), bytes, frames: self.total_frames })
            }
            Err(CommitError::Io(error)) => {
                let _ = fs::remove_file(self.stage.path("mix.f32"));
                let note = self.stage.keep().err().map(|e| format!(" (the video's retention could not be recorded: {e})")).unwrap_or_default();
                Err(VideoError::CommitFailed { artifact: self.output.clone(), destination: self.destination.clone(), message: format!("{error}{note}") })
            }
        }
    }
}

impl VideoSession for Session {
    fn layout(&self) -> &FrameLayout {
        &self.layout
    }

    fn acquire(&mut self) -> Result<FrameBuf, VideoError> {
        self.check()?;
        let buffer = self.pool.acquire()?;
        self.check()?;
        Ok(buffer)
    }

    fn submit(&mut self, frame: FrameBuf) -> Result<(), VideoError> {
        self.check()?;
        if frame.bytes().len() != self.layout.bytes {
            return Err(VideoError::Io(format!("A video frame holds {} bytes, {} were expected.", frame.bytes().len(), self.layout.bytes)));
        }
        if self.submitted >= self.total_frames {
            return Err(VideoError::Io("More frames than the export was started for.".into()));
        }
        if self.submitted == 0 {
            // The encoder thread reads the mix from the first frame on: it is complete and written by then.
            self.check_mix("Send the entire audio mix before the first video frame.")?;
            if let Some((file, _)) = &mut self.audio {
                file.flush().map_err(|e| VideoError::Io(format!("Audio writing stopped: {e}")))?;
            }
        }
        match self.tx.as_ref().map(|tx| tx.send(Message::Frame(frame))) {
            Some(Ok(())) => {
                self.submitted += 1;
                self.progress.add_submitted();
                Ok(())
            }
            _ => {
                self.check()?;
                Err(VideoError::Encoder("The video encoder stopped.".into()))
            }
        }
    }

    fn write_audio(&mut self, samples: &[f32]) -> Result<(), VideoError> {
        if !self.wants_audio {
            return Err(VideoError::Io("Enable audio when beginning the video export.".into()));
        }
        if self.submitted > 0 {
            return Err(VideoError::Io("Send the entire audio mix before the first video frame.".into()));
        }
        self.check()?;
        let expected = audio_bytes(self.total_frames, self.fps);
        let (file, written) = match &mut self.audio {
            Some(audio) => audio,
            slot => {
                let file = OpenOptions::new().write(true).create_new(true).open(self.stage.path("mix.f32")).map_err(|e| VideoError::Io(format!("Audio writing stopped: {e}")))?;
                slot.insert((file, 0))
            }
        };
        if samples.is_empty() || samples.len() % 2 != 0 || *written + samples.len() as u64 * 4 > expected || samples.iter().any(|s| !s.is_finite() || s.abs() > 1.0) {
            return Err(VideoError::Invalid { key: "desktop.videoExportService.errors.invalidStereoAudioChunk".into(), message: "Invalid stereo audio chunk.".into() });
        }
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        file.write_all(&bytes).map_err(|e| VideoError::Io(format!("Audio writing stopped: {e}")))?;
        *written += bytes.len() as u64;
        Ok(())
    }

    fn progress(&self) -> Arc<Progress> {
        self.progress.clone()
    }

    fn finish(mut self: Box<Self>) -> Result<Committed, VideoError> {
        let result = self.finish_inner();
        self.end_worker();
        result
    }

    fn abort(mut self: Box<Self>) {
        self.end_worker();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // The stage (a field dropped after this) is removed only once nothing writes into it.
        self.end_worker();
    }
}

/// The encoder thread.
struct Worker {
    rx: Receiver<Message>,
    encoders: Option<Encoders>,
    mix: Option<PathBuf>,
    frame: (u32, u32),
    fps: f64,
    total_frames: u32,
    /// Stereo sample pairs of the sound track: as long as the video.
    audio_frames: u64,
    max_bytes: u64,
    cancel: Cancel,
    progress: Arc<Progress>,
    failure: Arc<Mutex<Option<VideoError>>>,
}

/// One encoder's track in the muxer.
#[derive(Default)]
struct Track {
    index: Option<usize>,
    done: bool,
}

/// The muxer and what waits for it.
struct Sink {
    muxer: Muxer,
    started: bool,
    video: Track,
    audio: Option<Track>,
    aac: priming::Timing,
    pending: Vec<(bool, Vec<u8>, sys::AMediaCodecBufferInfo)>,
    pending_bytes: usize,
    written: u64,
    max_bytes: u64,
    encoded: u32,
}

impl Sink {
    fn described(&self) -> bool {
        self.video.index.is_some() && self.audio.as_ref().is_none_or(|a| a.index.is_some())
    }

    fn take_format(&mut self, video: bool, format: Option<Format>) -> Result<(), VideoError> {
        let format = format.ok_or_else(|| VideoError::Encoder("The encoder did not describe its output.".into()))?;
        if self.started {
            return Err(VideoError::Encoder("The encoder changed its output after the file was begun.".into()));
        }
        if !video {
            self.aac.reported = format.i32(c"encoder-delay").and_then(|delay| delay.try_into().ok());
        }
        let index = self.muxer.add_track(&format).map_err(VideoError::Encoder)?;
        match (video, &mut self.audio) {
            (true, _) => self.video.index = Some(index),
            (false, Some(audio)) => audio.index = Some(index),
            (false, None) => return Err(VideoError::Encoder("A sound track that was not asked for.".into())),
        }
        if self.described() {
            self.muxer.start().map_err(VideoError::Encoder)?;
            self.started = true;
            for (video, data, info) in std::mem::take(&mut self.pending) {
                self.write(video, &data, &info)?;
            }
            self.pending_bytes = 0;
        }
        Ok(())
    }

    fn write(&mut self, video: bool, data: &[u8], info: &sys::AMediaCodecBufferInfo) -> Result<(), VideoError> {
        if !self.started {
            self.pending_bytes += data.len();
            if self.pending_bytes > MAX_PENDING {
                return Err(VideoError::Encoder("The encoder did not describe its output.".into()));
            }
            self.pending.push((video, data.to_vec(), *info));
            return Ok(());
        }
        let track = if video { self.video.index } else { self.audio.as_ref().and_then(|a| a.index) }.expect("described");
        self.written += data.len() as u64;
        if self.written > self.max_bytes {
            return Err(VideoError::Encoder("Encoded video exceeds its size limit.".into()));
        }
        self.muxer.write(track, data, info).map_err(VideoError::Encoder)
    }

    /// Moves everything `codec` has finished into the muxer; returns when it has nothing more for now.
    fn drain(&mut self, codec: &mut Codec, video: bool, wait_us: i64) -> Result<(), VideoError> {
        let mut wait = wait_us;
        loop {
            match codec.dequeue_output(wait) {
                Output::TryAgain => return Ok(()),
                Output::FormatChanged => self.take_format(video, codec.output_format())?,
                Output::Failed(status) => return Err(VideoError::Encoder(format!("The phone's encoder stopped ({status})."))),
                Output::Buffer { index, info } => {
                    let result = (|| {
                        if info.flags & media::FLAG_CODEC_CONFIG == 0 && info.size > 0 {
                            let data = codec.output_buffer(index).map_err(VideoError::Encoder)?;
                            let (start, size) = (info.offset.max(0) as usize, info.size as usize);
                            let data = data.get(start..start + size).ok_or_else(|| VideoError::Encoder("The encoder gave a sample outside its buffer.".into()))?;
                            self.write(video, data, &info)?;
                            if video {
                                self.encoded += 1;
                            }
                        }
                        Ok(())
                    })();
                    codec.release_output(index);
                    result?;
                    if info.flags & media::FLAG_END_OF_STREAM != 0 {
                        match (video, &mut self.audio) {
                            (true, _) => self.video.done = true,
                            (false, Some(audio)) => audio.done = true,
                            _ => {}
                        }
                        return Ok(());
                    }
                }
            }
            wait = 0;
        }
    }
}

/// The sound waiting in the stage, fed to its encoder.
struct Sound {
    codec: Codec,
    legacy_google_aac: bool,
    reader: Option<BufReader<File>>,
    fed: u64,
    ended: bool,
    floats: Vec<u8>,
}

impl Worker {
    fn run(self) -> Result<Made, VideoError> {
        let failure = self.failure.clone();
        let result = self.encode();
        if let Err(error) = &result {
            failure.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(error.clone());
        }
        result
    }

    fn frame_time(&self, index: u64) -> u64 {
        (index as f64 * 1_000_000.0 / self.fps).round() as u64
    }

    fn cancelled(&self) -> Result<(), VideoError> {
        if self.cancel.is_cancelled() { Err(VideoError::Cancelled) } else { Ok(()) }
    }

    fn encode(mut self) -> Result<Made, VideoError> {
        let Encoders { mut video, planes, matrix, audio, legacy_google_aac, output, webm } = self.encoders.take().expect("the encoders are given once");
        let mut sink = Sink {
            muxer: Muxer::new(output.as_raw_fd(), webm).ok_or_else(|| VideoError::Encoder("The phone could not begin the video file.".into()))?,
            started: false,
            video: Track::default(),
            audio: audio.is_some().then(Track::default),
            aac: priming::Timing {
                android_aac: legacy_google_aac || matches!(audio.as_ref().and_then(Codec::name).as_deref(), Some("c2.android.aac.encoder" | "OMX.google.aac.encoder")),
                reported: None,
            },
            pending: Vec::new(),
            pending_bytes: 0,
            written: 0,
            max_bytes: self.max_bytes,
            encoded: 0,
        };
        let mut sound = audio.map(|codec| Sound { codec, legacy_google_aac, reader: None, fed: 0, ended: false, floats: Vec::new() });
        self.progress.set_phase(Phase::Rendering);
        let mut index: u64 = 0;
        loop {
            let message = self.rx.recv().unwrap_or(Message::Stop);
            match message {
                Message::Stop => return Err(VideoError::Cancelled),
                Message::Finish => break,
                Message::Frame(frame) => {
                    if index == 0
                        && let (Some(sound), Some(mix)) = (&mut sound, &self.mix)
                    {
                        sound.reader = Some(BufReader::new(File::open(mix).map_err(|e| VideoError::Io(format!("Audio writing stopped: {e}")))?));
                    }
                    let slot = loop {
                        self.cancelled()?;
                        if let Some(slot) = video.dequeue_input(WAIT_US).map_err(VideoError::Encoder)? {
                            break slot;
                        }
                        sink.drain(&mut video, true, 0)?;
                    };
                    let buffer = video.input_buffer(slot).map_err(VideoError::Encoder)?;
                    let needed = planes.bytes();
                    if buffer.len() < needed {
                        return Err(VideoError::Encoder(format!("The encoder's input buffer holds {} bytes, a frame needs {needed}.", buffer.len())));
                    }
                    yuv::convert(frame.bytes(), self.frame.0, self.frame.1, matrix, &planes, buffer);
                    let full = (planes.stride * planes.slice_height * 3 / 2).min(buffer.len()).max(needed);
                    drop(frame);
                    video.queue_input(slot, full, self.frame_time(index), 0).map_err(VideoError::Encoder)?;
                    self.progress.add_written();
                    index += 1;
                    if let Some(sound) = &mut sound {
                        self.feed(sound, &mut sink, self.frame_time(index) + AUDIO_AHEAD_US)?;
                    }
                    sink.drain(&mut video, true, 0)?;
                    self.progress.set_encoded(sink.encoded as u64);
                }
            }
        }
        // The end: the video's end of stream, the rest of the sound and its end, then everything they still hold.
        if index != self.total_frames as u64 {
            return Err(VideoError::Io("Send every video frame before finishing the export.".into()));
        }
        loop {
            self.cancelled()?;
            if let Some(slot) = video.dequeue_input(WAIT_US).map_err(VideoError::Encoder)? {
                video.queue_input(slot, 0, self.frame_time(index), media::FLAG_END_OF_STREAM).map_err(VideoError::Encoder)?;
                break;
            }
            sink.drain(&mut video, true, 0)?;
        }
        while !sink.video.done || sink.audio.as_ref().is_some_and(|a| !a.done) {
            self.cancelled()?;
            if let Some(sound) = &mut sound {
                self.feed(sound, &mut sink, u64::MAX)?;
                if !sink.audio.as_ref().is_some_and(|a| a.done) {
                    sink.drain(&mut sound.codec, false, if sink.video.done { WAIT_US } else { 0 })?;
                }
            }
            if !sink.video.done {
                sink.drain(&mut video, true, WAIT_US)?;
            }
            self.progress.set_encoded(sink.encoded as u64);
        }
        if !sink.started {
            return Err(VideoError::Encoder("The encoder did not describe its output.".into()));
        }
        sink.muxer.stop().map_err(VideoError::Encoder)?;
        let frames = sink.encoded;
        let aac = sink.aac;
        drop(sink);
        if !webm && sound.is_some() {
            priming::align(&mut &output, aac, self.audio_frames).map_err(|error| VideoError::Io(error.to_string()))?;
        }
        output.sync_all().map_err(|e| VideoError::Io(e.to_string()))?;
        Ok(Made { frames })
    }

    /// Feeds the sound to its encoder up to `until_us`, and its end once it is all in; then takes what it made.
    fn feed(&self, sound: &mut Sound, sink: &mut Sink, until_us: u64) -> Result<(), VideoError> {
        while !sound.ended && sound.fed * 1_000_000 / AUDIO_RATE as u64 <= until_us {
            let Some(slot) = sound.codec.dequeue_input(0).map_err(VideoError::Encoder)? else { break };
            let time = sound.fed * 1_000_000 / AUDIO_RATE as u64;
            let buffer = sound.codec.input_buffer(slot).map_err(VideoError::Encoder)?;
            let cap = AUDIO_CHUNK.min(buffer.len() / 4);
            let (count, from_mix) = priming::pcm_window(self.audio_frames, sound.fed, cap, sound.legacy_google_aac);
            if cap == 0 && sound.fed < self.audio_frames {
                return Err(VideoError::Encoder("The audio encoder supplied an empty input buffer.".into()));
            }
            if count == 0 {
                sound.codec.queue_input(slot, 0, time, media::FLAG_END_OF_STREAM).map_err(VideoError::Encoder)?;
                sound.ended = true;
                break;
            }
            // 32-bit floats from the mix, 16-bit samples to the encoder; a mix shorter than the video ends in silence.
            sound.floats.resize(count * 8, 0);
            let mut got = 0;
            if let Some(reader) = &mut sound.reader {
                while got < from_mix * 8 {
                    match reader.read(&mut sound.floats[got..from_mix * 8]) {
                        Ok(0) => break,
                        Ok(n) => got += n,
                        Err(e) => return Err(VideoError::Io(format!("Audio writing stopped: {e}"))),
                    }
                }
            }
            sound.floats[got..].fill(0);
            for (pcm, float) in buffer[..count * 4].chunks_exact_mut(2).zip(sound.floats.chunks_exact(4)) {
                let value = f32::from_le_bytes(float.try_into().expect("four bytes"));
                pcm.copy_from_slice(&((value.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
            }
            sound.codec.queue_input(slot, count * 4, time, 0).map_err(VideoError::Encoder)?;
            sound.fed += count as u64;
        }
        sink.drain(&mut sound.codec, false, 0)
    }
}

/// The audio format of a container's sound track.
pub(crate) fn audio_format(container: Container) -> Option<Format> {
    let media_type = match container {
        Container::Mp4 => "audio/mp4a-latm",
        Container::Webm => "audio/opus",
        _ => return None,
    };
    let mut format = Format::new();
    format.set_str(key::MIME, media_type);
    format.set_i32(key::SAMPLE_RATE, AUDIO_RATE as i32);
    format.set_i32(key::CHANNEL_COUNT, 2);
    // Today's sound bitrate (`-b:a 192k`), and AAC's low-complexity profile.
    format.set_i32(key::BIT_RATE, 192_000);
    if container == Container::Mp4 {
        format.set_i32(key::AAC_PROFILE, media::AAC_LC);
    }
    format.set_i32(key::MAX_INPUT_SIZE, (AUDIO_CHUNK * 4 * 4) as i32);
    Some(format)
}
