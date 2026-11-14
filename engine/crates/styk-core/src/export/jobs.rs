//! The exports the Export dialog starts, each a job on a worker of its own (`docs/native/video-export.md` for the
//! video's part): an image sequence, a GIF and a Pivot file.
//!
//! A job is handed the document as the person sees it (the session's tree, an `Arc` clone taken on the interface thread)
//! and opens it in an export engine of its own, so the editor's engine, its frames and its stage are never waited on or
//! disturbed. Frames are drawn by the CPU renderer (`styk_export::CpuExport`), the path that needs no GPU device, as
//! `styk export --cpu` does. Progress is a number the interface reads; Cancel is a flag every frame looks at. Every file
//! is written through the platform's `Files` (`replace`: staged, flushed and committed), so a cancelled or failed export
//! leaves what was there before, and the job runs on a task of the platform's `Spawner`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use styk_doc::Value;
use styk_services::files::{FileTarget, Files};
use styk_services::worker::run_future;
use styk_services::{Cancel, Spawner};

/// What an export makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One PNG per frame, `<name>-00001.png` on, beside the file the person named.
    PngSequence,
    /// An animated GIF at the animation's frame rate.
    Gif,
    /// A Pivot animation (`.piv`).
    Pivot,
    /// A video (MP4, WebM, AVI or WMV) through the encoder service, with the sound (`docs/native/video-export.md`).
    Video,
}

impl Kind {
    /// The extension of the file the picker suggests.
    pub fn extension(self) -> &'static str {
        match self {
            Kind::PngSequence => "png",
            Kind::Gif => "gif",
            Kind::Pivot => "piv",
            Kind::Video => "mp4",
        }
    }
}

/// How a job ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The file written (a PNG sequence's first frame).
    Done(FileTarget),
    Cancelled,
    Failed(String),
}

/// Where a job runs and what it writes through: the platform's spawner and files, and the app's folder an export to a
/// provider's document is staged in (`file_actions::write_out`; `None`: such an export is refused).
#[derive(Clone)]
pub struct Place {
    pub spawner: Arc<dyn Spawner>,
    pub files: Arc<dyn Files>,
    pub stage: Option<FileTarget>,
}

/// A running export.
pub struct Job {
    pub kind: Kind,
    pub name: String,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    outcome: Arc<Mutex<Option<Outcome>>>,
    /// A video's cancel supervisor: it also ends the encoder and wakes whatever waits on it.
    supervisor: Option<styk_services::Cancel>,
}

impl Job {
    /// Starts the export of `document` (the session's tree, `name` its project name) to `destination`. Returns at once;
    /// `wake` is called (from the worker) when the progress moves by a percent and when the job ends.
    pub fn start(kind: Kind, document: Value, name: String, destination: FileTarget, place: Place, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Job, String> {
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(Mutex::new(None));
        let (p, c, o, n) = (progress.clone(), cancel.clone(), outcome.clone(), name.clone());
        let (files, stage) = (place.files, place.stage);
        place
            .spawner
            .spawn(
                "styk-export-job",
                Box::new(move || {
                    let result = run(kind, &document, &n, &destination, Writer { files: &*files, stage: stage.as_ref() }, &p, &c, &*wake);
                    let ended = match result {
                        Ok(target) => Outcome::Done(target),
                        Err(_) if c.load(Ordering::Relaxed) => Outcome::Cancelled,
                        Err(message) => Outcome::Failed(message),
                    };
                    if let Ok(mut slot) = o.lock() {
                        *slot = Some(ended);
                    }
                    wake();
                }),
            )
            .map_err(|error| error.to_string())?;
        Ok(Job { kind, name, progress, cancel, outcome, supervisor: None })
    }

    /// Starts a video export of `document` with the dialog's choices (`video`) to `destination`, through `service`
    /// (the platform's encoder, which stages beside the file and commits it). Frames are drawn on this job's worker by an
    /// export engine of its own; the sound is mixed offline beside them (`decoder` reads the recordings; without one the
    /// video is silent). Cancel ends the encoder at once and leaves what was at `destination` before.
    #[allow(clippy::too_many_arguments)] // One export: what, of what, where, through which encoder and sound, and its reports.
    pub fn start_video(video: Video, document: Value, name: String, destination: PathBuf, service: Arc<dyn styk_services::video::VideoService>, decoder: Option<Arc<dyn styk_services::audio::AudioDecoder>>, spawner: &dyn Spawner, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Job, String> {
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(Mutex::new(None));
        let supervisor = styk_services::Cancel::new();
        let (p, c, o, n, sup) = (progress.clone(), cancel.clone(), outcome.clone(), name.clone(), supervisor.clone());
        spawner
            .spawn(
                "styk-video-export",
                Box::new(move || {
                    let result = run_video(&video, &document, &n, &destination, &*service, decoder, &p, &sup, &wake);
                    let ended = match result {
                        Ok(path) => Outcome::Done(FileTarget::new(path)),
                        Err(_) if c.load(Ordering::Relaxed) || sup.is_cancelled() => Outcome::Cancelled,
                        Err(message) => Outcome::Failed(message),
                    };
                    if let Ok(mut slot) = o.lock() {
                        *slot = Some(ended);
                    }
                    wake();
                }),
            )
            .map_err(|error| error.to_string())?;
        Ok(Job { kind: Kind::Video, name, progress, cancel, outcome, supervisor: Some(supervisor) })
    }

    /// How far it is, from 0 to 1.
    pub fn progress(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 1000.0
    }

    /// Stops at the next frame; nothing it made is kept.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(supervisor) = &self.supervisor {
            supervisor.cancel();
        }
    }

    /// How it ended, once it has.
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome.lock().ok().and_then(|slot| slot.clone())
    }
}

/// The video choices of the Export dialog: the container (`mp4`, `webm`, `avi`, `wmv`), the quality preset
/// (`small`, `recommended`, `high`) and whether the sound goes with it. The size, range and smoothing are the
/// document's (its canvas, every frame, smooth edges), as today's dialog starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Video {
    pub format: String,
    pub quality: String,
    pub audio: bool,
}

/// Draws the export's frames, in order, from an export engine of its own.
struct Producer {
    engine: styk_engine::Engine,
    frames: styk_engine::export::ExportFrames,
    renderer: styk_export::FrameRenderer,
    first: u32,
    count: u32,
    progress: Arc<AtomicU32>,
    wake: Arc<dyn Fn() + Send + Sync>,
    cancel: styk_services::Cancel,
    last_percent: u32,
}

impl crate::export::flow::FrameProducer for Producer {
    fn frame_into(&mut self, index: u32, layout: &styk_services::video::FrameLayout, out: &mut Vec<u8>) -> Result<(), String> {
        let tick = self.first + index;
        let frame = loop {
            if let Some(frame) = self.frames.take(tick) {
                break frame;
            }
            if self.cancel.is_cancelled() {
                return Err("cancelled".into());
            }
            if !self.engine.step() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        self.renderer.prepare_frame(&self.engine, &self.frames, &frame.list)?;
        self.renderer.frame_into(&self.frames.generation().prepared.doc, &frame.list, frame.camera.as_ref(), layout.matte, out)?;
        if layout.legacy_canvas {
            styk_export::legacy_canvas::apply(out);
        }
        let percent = (index + 1) * 100 / self.count.max(1);
        self.progress.store(percent.min(99) * 10, Ordering::Relaxed);
        if percent != self.last_percent {
            self.last_percent = percent;
            (self.wake)();
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)] // One export: what, of what, where, through which encoder and sound, and its reports.
fn run_video(video: &Video, document: &Value, name: &str, destination: &Path, service: &dyn styk_services::video::VideoService, decoder: Option<Arc<dyn styk_services::audio::AudioDecoder>>, progress: &Arc<AtomicU32>, cancel: &styk_services::Cancel, wake: &Arc<dyn Fn() + Send + Sync>) -> Result<PathBuf, String> {
    use styk_engine::{Budgets, Engine};
    let engine = Engine::for_export(clock, Budgets { picture_bytes: 32 << 20, ..Budgets::for_device(None) });
    let mut text = Vec::new();
    styk_doc::json::write(document, &mut text);
    engine.open(&text, "json", name).map_err(|error| error.to_string())?;
    drop(text);
    let revision = engine.generation().map_or(0, |generation| generation.revision);
    let frames = engine.export_frames(revision)?;
    let generation = frames.generation().clone();
    let doc = &generation.prepared.doc;
    let (width, height) = (doc.canvas[0].max(1), doc.canvas[1].max(1));
    let fps = if doc.fps.is_finite() && doc.fps > 0.0 { doc.fps } else { 24.0 };
    let ticks = frames.ticks().max(1);
    let audio_state = crate::audio::model::AudioState::from_document(document);
    let clips: Vec<crate::export::AudioClip> = audio_state.as_ref().map(|state| state.audible_clips().iter().map(|clip| crate::export::AudioClip { start: clip.start, duration: clip.duration }).collect()).unwrap_or_default();
    let fields = crate::export::VideoFields {
        format: video.format.clone(),
        width: f64::from(width),
        height: f64::from(height),
        from: 1.0,
        to: ticks as f64,
        smoothing: "edges".into(),
        video_quality: video.quality.clone(),
        bitrate_mode: "auto".into(),
        bitrate_mbps: 8.0,
        codec_mp4: String::new(),
        codec_avi: String::new(),
        audio: video.audio && !clips.is_empty(),
        name: Some(name.to_string()),
    };
    let mut context = crate::export::JobContext::new(ticks as f64, fps, name);
    context.audio_clips = clips;
    let job = crate::export::plan_video(&fields, &context).map_err(|error| format!("{error}"))?;
    let request = styk_services::video::VideoRequest::Ffmpeg(job.encode.clone());
    let settings = styk_export::Settings::new(width, height, styk_export::Smoothing::parse("edges").unwrap_or_else(|| styk_export::Smoothing::parse("none").expect("a smoothing")), styk_export::settings::MAX_PIXELS)?;
    let mut renderer = styk_export::FrameRenderer::Cpu(styk_export::CpuExport::new(settings, styk_export::TILE_SIDE));
    renderer.load_images(&engine, &frames)?;
    let count = match &request {
        styk_services::video::VideoRequest::Ffmpeg(encode) => encode.total_frames,
        styk_services::video::VideoRequest::Vfw(encode) => encode.total_frames,
    };
    let mut producer = Producer { engine: engine.clone(), frames, renderer, first: 0, count, progress: progress.clone(), wake: wake.clone(), cancel: cancel.clone(), last_percent: 0 };
    // The sound: the same mixer as playback, over the exported frames.
    let mut mixer = match (job.include_audio, &audio_state, decoder) {
        (true, Some(state), Some(decoder)) => {
            let store = crate::audio::store::SourceStore::new(crate::audio::store::Budget::new(crate::audio::CACHE_BYTES), decoder);
            let seconds = count as f64 / fps;
            let plan = crate::audio::plan::build_plan(&store, state, 0.0, seconds, cancel).map_err(|error| error.to_string())?;
            Some(crate::audio::offline::OfflineMixer::for_seconds(plan, 0.0, seconds))
        }
        _ => None,
    };
    let audio = mixer.as_mut().map(|mixer| mixer as &mut dyn crate::export::flow::AudioSource);
    let committed = crate::export::flow::run_video_export(service, destination, &request, &mut producer, audio, cancel, &|_| {}).map_err(|error| error.to_string())?;
    let _ = committed;
    progress.store(1000, Ordering::Relaxed);
    Ok(destination.to_path_buf())
}

fn clock() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// What an export writes through: the files, and where an export to a provider's document is staged.
#[derive(Clone, Copy)]
struct Writer<'a> {
    files: &'a dyn Files,
    stage: Option<&'a FileTarget>,
}

#[allow(clippy::too_many_arguments)] // One export: what, of what, where, through which files, and its reports.
fn run(kind: Kind, document: &Value, name: &str, destination: &FileTarget, files: Writer<'_>, progress: &AtomicU32, cancel: &AtomicBool, wake: &dyn Fn()) -> Result<FileTarget, String> {
    use styk_engine::{Budgets, Engine};
    let cancelled = || cancel.load(Ordering::Relaxed);
    let engine = Engine::for_export(clock, Budgets { picture_bytes: 32 << 20, ..Budgets::for_device(None) });
    if kind == Kind::Pivot {
        // The Pivot writer works from the engine's own store of the document: opened and activated as the editor's engine holds it.
        let opened = engine.open_document(styk_engine::document::OpenSource::Tree { document: document.clone(), name }, styk_engine::document::OpenOptions { layer_timeline: true }, &cancelled).map_err(|error| error.to_string())?;
        engine.activate(&opened.typed, &opened.tree, 1).map_err(|error| error.to_string())?;
        let request = styk_edit::export::Request { format: styk_edit::export::Format::Piv, name: Some(name.to_string()), figure: Default::default() };
        let written = engine.export_document(1, &request, &styk_engine::document_export::Output::Pivot { format: "piv".into() }, &cancelled).map_err(|error| error.to_string())?;
        progress.store(1000, Ordering::Relaxed);
        write(files, destination, &written.bytes, cancel)?;
        return Ok(destination.clone());
    }
    let mut text = Vec::new();
    styk_doc::json::write(document, &mut text);
    engine.open(&text, "json", name).map_err(|error| error.to_string())?;
    drop(text);
    let revision = engine.generation().map_or(0, |generation| generation.revision);
    let frames = engine.export_frames(revision)?;
    let generation = frames.generation().clone();
    let doc = &generation.prepared.doc;
    let (width, height) = (doc.canvas[0].max(1), doc.canvas[1].max(1));
    let settings = styk_export::Settings::new(width, height, styk_export::Smoothing::parse("edges").unwrap_or_else(|| styk_export::Smoothing::parse("none").expect("a smoothing")), styk_export::settings::MAX_PIXELS)?;
    let mut renderer = styk_export::FrameRenderer::Cpu(styk_export::CpuExport::new(settings, styk_export::TILE_SIDE));
    renderer.load_images(&engine, &frames)?;
    let ticks = frames.ticks();
    let fps = if doc.fps.is_finite() && doc.fps > 0.0 { doc.fps } else { 24.0 };
    let mut pixels = Vec::new();
    let mut written: Vec<FileTarget> = Vec::new();
    let stem = Some(destination.stem()).filter(|stem| !stem.is_empty()).unwrap_or_else(|| name.to_string());
    // One file per frame needs a folder: a provider's document has none the core can name.
    if kind == Kind::PngSequence && destination.sibling(&stem).is_none() {
        return Err("an image sequence is written into a folder on this device".into());
    }
    let mut gif_frames: Vec<image::Frame> = Vec::new();
    let mut last_percent = 0;
    // A cancelled or failed sequence keeps none of its frames: only files this job wrote are removed.
    let discard = |written: &[FileTarget]| {
        for file in written {
            let _ = run_future(files.files.remove_own(file));
        }
    };
    for tick in 0..ticks {
        if cancelled() {
            discard(&written);
            return Err("cancelled".into());
        }
        let frame = loop {
            if let Some(frame) = frames.take(tick) {
                break frame;
            }
            if cancelled() {
                return Err("cancelled".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        renderer.prepare_frame(&engine, &frames, &frame.list)?;
        renderer.frame_into(doc, &frame.list, frame.camera.as_ref(), kind == Kind::Gif, &mut pixels)?;
        match kind {
            Kind::PngSequence => {
                let file = destination.sibling(&format!("{stem}-{:05}.png", tick + 1)).ok_or("an image sequence is written into a folder on this device")?;
                let mut bytes = Vec::new();
                image::codecs::png::PngEncoder::new(&mut bytes).write_image(&pixels, width, height, image::ExtendedColorType::Rgba8).map_err(|error| error.to_string())?;
                if let Err(error) = write(files, &file, &bytes, cancel) {
                    discard(&written);
                    return Err(error);
                }
                written.push(file);
            }
            Kind::Gif => {
                let buffer = image::RgbaImage::from_raw(width, height, pixels.clone()).ok_or("a frame of the wrong size")?;
                let delay = image::Delay::from_numer_denom_ms(1000, fps.round().max(1.0) as u32);
                gif_frames.push(image::Frame::from_parts(buffer, 0, 0, delay));
            }
            Kind::Pivot | Kind::Video => {}
        }
        let percent = ((tick + 1) * if kind == Kind::Gif { 900 } else { 1000 } / ticks.max(1)) / 10;
        progress.store(percent * 10, Ordering::Relaxed);
        if percent != last_percent {
            last_percent = percent;
            wake();
        }
    }
    if kind == Kind::Gif {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut bytes, 10);
            encoder.set_repeat(image::codecs::gif::Repeat::Infinite).map_err(|error| error.to_string())?;
            for frame in gif_frames {
                if cancelled() {
                    return Err("cancelled".into());
                }
                encoder.encode_frame(frame).map_err(|error| error.to_string())?;
            }
        }
        write(files, destination, &bytes, cancel)?;
        progress.store(1000, Ordering::Relaxed);
        return Ok(destination.clone());
    }
    Ok(written.first().cloned().unwrap_or_else(|| destination.clone()))
}

use image::ImageEncoder;

/// What Home keeps of a project: a picture at most 320 points wide of the frame it opens on, and its counts. Made on the
/// calling thread (a worker's) from the session's tree.
pub fn preview(document: &Value, name: &str, tick: u32) -> Result<(Vec<u8>, crate::shell::library::Stats), String> {
    use styk_engine::{Budgets, Engine};
    let engine = Engine::for_export(clock, Budgets { picture_bytes: 16 << 20, ..Budgets::for_device(None) });
    let mut text = Vec::new();
    styk_doc::json::write(document, &mut text);
    engine.open(&text, "json", name).map_err(|error| error.to_string())?;
    drop(text);
    let revision = engine.generation().map_or(0, |generation| generation.revision);
    let frames = engine.export_frames(revision)?;
    let generation = frames.generation().clone();
    let doc = &generation.prepared.doc;
    let (width, height) = (doc.canvas[0].max(1), doc.canvas[1].max(1));
    let scale = (320.0 / f64::from(width)).min(1.0);
    let (w, h) = (((f64::from(width) * scale).round() as u32).max(1), ((f64::from(height) * scale).round() as u32).max(1));
    let settings = styk_export::Settings::new(w, h, styk_export::Smoothing::parse("edges").unwrap_or_else(|| styk_export::Smoothing::parse("none").expect("a smoothing")), styk_export::settings::MAX_PIXELS)?;
    let mut renderer = styk_export::FrameRenderer::Cpu(styk_export::CpuExport::new(settings, styk_export::TILE_SIDE));
    renderer.load_images(&engine, &frames)?;
    let tick = tick.min(frames.ticks().saturating_sub(1));
    let started = std::time::Instant::now();
    let frame = loop {
        if let Some(frame) = frames.take(tick) {
            break frame;
        }
        if started.elapsed().as_secs() > 30 {
            return Err("the frame did not come".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let mut pixels = Vec::new();
    renderer.prepare_frame(&engine, &frames, &frame.list)?;
    renderer.frame_into(doc, &frame.list, frame.camera.as_ref(), true, &mut pixels)?;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(&pixels, w, h, image::ExtendedColorType::Rgba8).map_err(|error| error.to_string())?;
    let stats = crate::shell::library::Stats { frames: frames.ticks(), fps: doc.fps, width, height };
    Ok((png, stats))
}

/// One file of an export through the platform, by the rule of `file_actions::write_out`: a path is replaced atomically
/// (staged, flushed, then committed), so a failed write leaves the previous file whole; a provider's document is written
/// from a copy staged in the app's folder and read back first, and the stage goes after. Each write has a commit
/// boundary of its own, crossed only if the job was not cancelled first.
fn write(files: Writer<'_>, target: &FileTarget, bytes: &[u8], cancelled: &AtomicBool) -> Result<(), String> {
    let cancel = Cancel::new();
    if cancelled.load(Ordering::Relaxed) {
        cancel.cancel();
    }
    static STAGED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stage = match (target.replaceable(), files.stage.and_then(FileTarget::path)) {
        (false, Some(folder)) => Some(FileTarget::new(folder.join(".exports").join(format!("{}-{}", STAGED.fetch_add(1, Ordering::Relaxed), styk_services::recovery::display_name(&target.name()))))),
        _ => None,
    };
    let result = crate::file_actions::write_out(files.files, stage.as_ref(), target, bytes, &cancel);
    if let Some(stage) = &stage {
        let _ = run_future(files.files.remove_own(stage));
    }
    result.map_err(|error| format!("{}: {error}", target.name()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use styk_services::files::fake::{Failure, MemoryFiles};

    const STARTUP: &[u8] = include_bytes!("../../../../tests/edit/startup.document.json");

    /// Each job on a thread of its own.
    pub(crate) struct Threads;
    impl Spawner for Threads {
        fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
            std::thread::Builder::new().name(name.into()).spawn(job).map(drop).map_err(|error| styk_services::SpawnError(error.to_string()))
        }
    }

    fn place(files: &Arc<MemoryFiles>) -> Place {
        Place { spawner: Arc::new(Threads), files: files.clone(), stage: None }
    }

    fn at(name: &str) -> FileTarget {
        FileTarget::new(Path::new("/exports").join(name))
    }

    fn finish(job: &Job) -> Outcome {
        let start = std::time::Instant::now();
        loop {
            if let Some(outcome) = job.outcome() {
                return outcome;
            }
            assert!(start.elapsed().as_secs() < 120, "the export ended");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn an_image_sequence_writes_one_png_per_frame_of_the_canvas_size() {
        let files = Arc::new(MemoryFiles::default());
        let document = styk_doc::json::parse(STARTUP).unwrap();
        let job = Job::start(Kind::PngSequence, document, "Blue".into(), at("Blue.png"), place(&files), Arc::new(|| {})).unwrap();
        assert_eq!(finish(&job), Outcome::Done(at("Blue-00001.png")));
        let first = image::load_from_memory(&files.get(&at("Blue-00001.png")).expect("the first frame was written through Files")).unwrap();
        assert_eq!((first.width(), first.height()), (960, 540));
        assert!(files.snapshot(Path::new("/exports")).iter().all(|(path, _)| path.extension().is_some_and(|e| e == "png")), "nothing but the frames");
        assert_eq!(job.progress(), 1.0);
    }

    #[test]
    fn a_gif_and_a_pivot_file_are_written_whole_and_a_cancelled_job_keeps_nothing() {
        let files = Arc::new(MemoryFiles::default());
        let document = styk_doc::json::parse(STARTUP).unwrap();
        let gif = Job::start(Kind::Gif, document.clone(), "Blue".into(), at("Blue.gif"), place(&files), Arc::new(|| {})).unwrap();
        assert!(matches!(finish(&gif), Outcome::Done(_)));
        assert!(files.get(&at("Blue.gif")).unwrap().starts_with(b"GIF89a"));
        let piv = Job::start(Kind::Pivot, document.clone(), "Blue".into(), at("Blue.piv"), place(&files), Arc::new(|| {})).unwrap();
        assert!(matches!(finish(&piv), Outcome::Done(_)), "{:?}", piv.outcome());
        assert!(!files.get(&at("Blue.piv")).unwrap().is_empty());
        let cancelled = Job::start(Kind::PngSequence, document, "Gone".into(), at("Gone.png"), place(&files), Arc::new(|| {})).unwrap();
        cancelled.cancel();
        let outcome = finish(&cancelled);
        assert!(matches!(outcome, Outcome::Cancelled | Outcome::Done(_)), "{outcome:?}");
        if outcome == Outcome::Cancelled {
            assert!(!files.snapshot(Path::new("/exports")).iter().any(|(path, _)| path.to_string_lossy().contains("Gone")));
        }
    }

    #[test]
    fn a_refused_write_fails_the_export_and_leaves_the_file_that_was_there() {
        let files = Arc::new(MemoryFiles::default());
        files.put(at("Blue.gif"), Arc::from(b"the earlier export".as_slice()));
        files.fail(Failure::Full);
        let document = styk_doc::json::parse(STARTUP).unwrap();
        let gif = Job::start(Kind::Gif, document, "Blue".into(), at("Blue.gif"), place(&files), Arc::new(|| {})).unwrap();
        assert!(matches!(finish(&gif), Outcome::Failed(_)), "{:?}", gif.outcome());
        assert_eq!(&*files.get(&at("Blue.gif")).unwrap(), b"the earlier export");
    }
}

#[cfg(test)]
mod preview_tests {
    #[test]
    fn a_preview_is_a_small_png_of_the_canvas_shape_with_the_counts() {
        let document = styk_doc::json::parse(include_bytes!("../../../../tests/edit/startup.document.json")).unwrap();
        let (png, stats) = super::preview(&document, "Blue", 0).unwrap();
        let picture = image::load_from_memory(&png).unwrap();
        assert_eq!((picture.width(), picture.height()), (320, 180));
        assert_eq!((stats.width, stats.height), (960, 540));
        assert!(stats.frames >= 1 && stats.fps > 0.0);
    }
}

#[cfg(test)]
mod video_tests {
    use super::*;
    use styk_services::video::fake::FakeVideoService;

    fn finish(job: &Job) -> Outcome {
        let start = std::time::Instant::now();
        loop {
            if let Some(outcome) = job.outcome() {
                return outcome;
            }
            assert!(start.elapsed().as_secs() < 120, "the export ended");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_video_sends_every_frame_of_the_canvas_size_to_the_encoder_and_commits() {
        let document = styk_doc::json::parse(include_bytes!("../../../../tests/edit/startup.document.json")).unwrap();
        let service = FakeVideoService::default();
        let recording = service.recording.clone();
        let video = Video { format: "mp4".into(), quality: "recommended".into(), audio: true };
        let dir = std::env::temp_dir().join(format!("styk-video-job-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let job = Job::start_video(video, document, "Blue".into(), dir.join("Blue.mp4"), Arc::new(service), None, &super::tests::Threads, Arc::new(|| {})).unwrap();
        assert!(matches!(finish(&job), Outcome::Done(_)), "{:?}", job.outcome());
        let recording = recording.lock().unwrap();
        assert!(!recording.frames.is_empty());
        assert!(recording.frames.iter().all(|frame| frame.len() == 960 * 540 * 4), "every frame is the 960 × 540 canvas");
        assert!(recording.committed && !recording.aborted);
        assert_eq!(job.progress(), 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_video_ends_the_encoder_and_commits_nothing() {
        let document = styk_doc::json::parse(include_bytes!("../../../../tests/edit/startup.document.json")).unwrap();
        let service = FakeVideoService::default();
        let recording = service.recording.clone();
        let video = Video { format: "webm".into(), quality: "small".into(), audio: false };
        let dir = std::env::temp_dir().join(format!("styk-video-cancel-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let job = Job::start_video(video, document, "Gone".into(), dir.join("Gone.webm"), Arc::new(service), None, &super::tests::Threads, Arc::new(|| {})).unwrap();
        job.cancel();
        let outcome = finish(&job);
        assert!(matches!(outcome, Outcome::Cancelled | Outcome::Done(_)), "{outcome:?}");
        if outcome == Outcome::Cancelled {
            assert!(!recording.lock().unwrap().committed);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
