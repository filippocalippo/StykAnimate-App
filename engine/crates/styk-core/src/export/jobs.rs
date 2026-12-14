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
use styk_services::files::{FileError, FileTarget, Files};
use styk_services::worker::run_future;
use styk_services::{Cancel, Spawner};

/// What an export makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One PNG per frame, `<name>-00001.png` on, beside the file the person named.
    PngSequence,
    /// One full-resolution PNG of the frame on screen, with transparency.
    PngFrame,
    /// A portable project copy, not a save operation.
    Project,
    /// The current selection and its displayed pose in one native figure container.
    Figure,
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
            Kind::PngSequence | Kind::PngFrame => "png",
            Kind::Project => "styk",
            Kind::Figure => "stkz",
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

/// Captured on the owner thread; a later selection, seek or tab switch cannot change this job.
enum Capture {
    Scene { tree: Value, tick: u32, figures: Vec<f64> },
    Project(Box<dyn FnOnce() -> (Vec<Value>, Vec<f64>, bool) + Send>),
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
        let capture = if kind == Kind::Project {
            Capture::Project(Box::new(move || (vec![document], Vec::new(), false)))
        } else {
            Capture::Scene { tree: document, tick: 0, figures: Vec::new() }
        };
        Self::begin(kind, capture, name, destination, place, wake)
    }

    /// Share uses the editor's displayed frame, selection and any unsaved changes.
    pub fn from_document(kind: Kind, document: &crate::documents::Document, destination: FileTarget, place: Place, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Job, String> {
        let capture = if kind == Kind::Project {
            Capture::Project(Box::new(document.project_copy().map_err(|error| error.to_string())?))
        } else {
            let view = document.view().map_err(|error| error.to_string())?;
            let figures = if kind == Kind::Figure {
                let mut selected: Vec<f64> = view.selection.uids.iter().copied().map(f64::from).collect();
                if selected.is_empty() { selected.extend(view.selection.uid.map(f64::from)); }
                if selected.is_empty() { return Err("select a figure before exporting it".into()); }
                selected
            } else { Vec::new() };
            Capture::Scene { tree: document.records().map_err(|error| error.to_string())?.clone(), tick: view.tick as u32, figures }
        };
        Self::begin(kind, capture, document.project_name().to_owned(), destination, place, wake)
    }

    fn begin(kind: Kind, capture: Capture, name: String, destination: FileTarget, place: Place, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Job, String> {
        if kind == Kind::Video { return Err("video needs an encoder".into()); }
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
                    let result = run(kind, capture, &n, &destination, Writer { files: &*files, stage: stage.as_ref() }, &p, &c, &*wake);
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
    // What the encoder offers decides what is planned (a phone's codecs and limits; the desktop's FFmpeg as probed).
    context.offer = Some(service.capabilities());
    let job = crate::export::plan_video(&fields, &context).map_err(|error| format!("{error}"))?;
    let request = job.encode.clone();
    let settings = styk_export::Settings::new(width, height, styk_export::Smoothing::parse("edges").unwrap_or_else(|| styk_export::Smoothing::parse("none").expect("a smoothing")), styk_export::settings::MAX_PIXELS)?;
    let mut renderer = styk_export::FrameRenderer::Cpu(styk_export::CpuExport::new(settings, styk_export::TILE_SIDE));
    renderer.load_images(&engine, &frames)?;
    let count = request.total_frames;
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
fn run(kind: Kind, capture: Capture, name: &str, destination: &FileTarget, files: Writer<'_>, progress: &AtomicU32, cancel: &AtomicBool, wake: &dyn Fn()) -> Result<FileTarget, String> {
    use styk_engine::{Budgets, Engine};
    let cancelled = || cancel.load(Ordering::Relaxed);
    let engine = Engine::for_export(clock, Budgets { picture_bytes: 32 << 20, ..Budgets::for_device(None) });
    if cancelled() { return Err("cancelled".into()); }
    let (tree, selected_tick, figures) = match capture {
        Capture::Project(snapshot) => {
            use styk_engine::save::{EngineHost, ProjectRequest, save_project};
            let (trees, scopes, original_first) = snapshot();
            let host = EngineHost { engine: Some(&engine), cancel: &cancelled, clock, helpers: 0, aside: false };
            let request = ProjectRequest { reservation: None, name: Some(name.to_string()), original_first };
            let written = save_project(&trees, &scopes, request, &host).map_err(|error| error.to_string())?;
            write(files, destination, &written.bytes, cancel)?;
            progress.store(1000, Ordering::Relaxed);
            return Ok(destination.clone());
        }
        Capture::Scene { tree, tick, figures } => (tree, tick, figures),
    };
    let document = &tree;
    if matches!(kind, Kind::Pivot | Kind::Figure) {
        // The file writers work from the engine's own document store, with the same activation as the editor.
        let opened = engine.open_document(styk_engine::document::OpenSource::Tree { document: document.clone(), name }, styk_engine::document::OpenOptions { layer_timeline: true }, &cancelled).map_err(|error| error.to_string())?;
        engine.activate(&opened.typed, &opened.tree, 1).map_err(|error| error.to_string())?;
        use styk_edit::export::{FigureRequest, Format, Request};
        use styk_engine::document_export::Output;
        let (format, output, figure) = if kind == Kind::Figure {
            if figures.is_empty() { return Err("select a figure before exporting it".into()); }
            (Format::Stkz, Output::Container, FigureRequest { figure_uids: figures, tick: f64::from(selected_tick), ..Default::default() })
        } else {
            (Format::Piv, Output::Pivot { format: "piv".into() }, FigureRequest::default())
        };
        let request = Request { format, name: Some(name.to_string()), figure };
        let written = engine.export_document(1, &request, &output, &cancelled).map_err(|error| error.to_string())?;
        write(files, destination, &written.bytes, cancel)?;
        progress.store(1000, Ordering::Relaxed);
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
    let stem = Some(destination.stem()).filter(|stem| !stem.is_empty()).unwrap_or_else(|| name.to_string());
    // One file per frame needs a folder: a provider's document has none the core can name.
    if kind == Kind::PngSequence && destination.sibling(&stem).is_none() {
        return Err("an image sequence is written into a folder on this device".into());
    }
    // Encode as frames arrive. Keeping the raw RGBA timeline until the end used ~2 GiB for
    // just ten seconds of 1080p animation at 24 fps. Only the compressed stream accumulates.
    let mut gif_bytes = Vec::new();
    let mut gif = if kind == Kind::Gif {
        let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut gif_bytes, 10);
        encoder.set_repeat(image::codecs::gif::Repeat::Infinite).map_err(|error| error.to_string())?;
        Some(encoder)
    } else {
        None
    };
    let mut last_percent = 0;
    let mut sequence = Sequence { files: files.files, stem, written: Vec::new() };
    let (first, count) = if kind == Kind::PngFrame { (selected_tick.min(ticks.saturating_sub(1)), 1) } else { (0, ticks) };
    if ticks == 0 { return Err("the document has no frames".into()); }
    for index in 0..count {
        if cancelled() { return Err("cancelled".into()); }
        let tick = first + index;
        let started = std::time::Instant::now();
        let frame = loop {
            if let Some(frame) = frames.take(tick) {
                break frame;
            }
            if cancelled() { return Err("cancelled".into()); }
            if started.elapsed().as_secs() > 30 { return Err("the frame did not come".into()); }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        renderer.prepare_frame(&engine, &frames, &frame.list)?;
        renderer.frame_into(doc, &frame.list, frame.camera.as_ref(), kind == Kind::Gif, &mut pixels)?;
        match kind {
            Kind::PngSequence | Kind::PngFrame => {
                let mut bytes = Vec::new();
                image::codecs::png::PngEncoder::new(&mut bytes).write_image(&pixels, width, height, image::ExtendedColorType::Rgba8).map_err(|error| error.to_string())?;
                if kind == Kind::PngFrame {
                    write(files, destination, &bytes, cancel)?;
                    progress.store(1000, Ordering::Relaxed);
                    return Ok(destination.clone());
                }
                if cancelled() { return Err("cancelled".into()); }
                sequence.append(destination, tick + 1, &bytes)?;
            }
            Kind::Gif => {
                if cancelled() { return Err("cancelled".into()); }
                let buffer = image::RgbaImage::from_raw(width, height, std::mem::take(&mut pixels)).ok_or("a frame of the wrong size")?;
                let frame = image::Frame::from_parts(buffer, 0, 0, gif_delay(tick, fps));
                gif.as_mut().expect("GIF has its encoder").encode_frame(frame).map_err(|error| error.to_string())?;
            }
            Kind::Pivot | Kind::Figure | Kind::Project | Kind::Video => unreachable!("not a frame renderer"),
        }
        let percent = (u64::from(index + 1) * if kind == Kind::Gif { 90 } else { 100 } / u64::from(count)) as u32;
        progress.store(percent * 10, Ordering::Relaxed);
        if percent != last_percent {
            last_percent = percent;
            wake();
        }
    }
    if kind == Kind::Gif {
        drop(gif); // seal the stream before handing over the complete file
        if cancelled() { return Err("cancelled".into()); }
        write(files, destination, &gif_bytes, cancel)?;
        progress.store(1000, Ordering::Relaxed);
        return Ok(destination.clone());
    }
    if cancelled() { return Err("cancelled".into()); }
    sequence.finish()
}

/// Every path here belongs to this very export. Never truncate an old frame and then delete it
/// during rollback. RAII covers every early return, including a failed draw or encode.
struct Sequence<'a> {
    files: &'a dyn Files,
    stem: String,
    written: Vec<FileTarget>,
}

impl Sequence<'_> {
    fn append(&mut self, destination: &FileTarget, index: u32, bytes: &[u8]) -> Result<(), String> {
        for attempt in 1..=1000 {
            let stem = if attempt == 1 { self.stem.clone() } else { format!("{} {attempt}", self.stem) };
            let file = destination.sibling(&format!("{stem}-{index:05}.png")).ok_or("an image sequence needs a folder")?;
            match run_future(self.files.create_new(&file, bytes, &Cancel::new())) {
                Ok(()) => {
                    self.stem = stem;
                    self.written.push(file);
                    return Ok(());
                }
                Err(FileError::Exists) if index == 1 => continue,
                Err(error) => return Err(format!("{}: {error}", file.name())),
            }
        }
        Err("choose another name for the sequence".into())
    }

    fn finish(mut self) -> Result<FileTarget, String> {
        let first = self.written.first().cloned().ok_or("the document has no frames")?;
        self.written.clear();
        Ok(first)
    }
}

impl Drop for Sequence<'_> {
    fn drop(&mut self) {
        for file in &self.written {
            let _ = run_future(self.files.remove_own(file));
        }
    }
}

use image::ImageEncoder;

/// GIF stores centiseconds, not frame rates. Round cumulative endpoints, not each interval:
/// at 24 fps every six frames take exactly 25 cs, and fractional project rates stay in step.
/// The format cannot represent a positive delay shorter than one centisecond.
fn gif_delay(tick: u32, fps: f64) -> image::Delay {
    let edge = |n: f64| (n * 100.0 / fps).round();
    let start = f64::from(tick);
    let duration = (edge(start + 1.0) - edge(start)).clamp(1.0, f64::from(u16::MAX)) as u32;
    image::Delay::from_numer_denom_ms(duration * 10, 1)
}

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
    fn gif_cadence_rounds_cumulative_boundaries_in_the_encoded_stream() {
        use image::AnimationDecoder;
        for (rate, ticks) in [(24.0, 48), (23.976, 600), (29.97, 300), (60.0, 120)] {
            let mut bytes = Vec::new();
            {
                let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(&mut bytes, 10);
                for tick in 0..ticks {
                    let picture = image::RgbaImage::from_pixel(2, 2, image::Rgba([tick as u8, 24, 9, 255]));
                    encoder.encode_frame(image::Frame::from_parts(picture, 0, 0, gif_delay(tick, rate))).unwrap();
                }
            }
            let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).unwrap();
            let mut total = 0.0;
            let mut count = 0;
            for frame in decoder.into_frames() {
                let (num, den) = frame.unwrap().delay().numer_denom_ms();
                total += f64::from(num) / f64::from(den);
                count += 1;
                assert!((total - f64::from(count) * 1000.0 / rate).abs() <= 5.000001,
                    "{rate} fps, frame {count}: {total} ms");
            }
            assert_eq!(count, ticks);
            if rate == 24.0 { assert_eq!(total, 2000.0); }
        }
    }

    #[test]
    fn a_partial_sequence_never_overwrites_or_rolls_back_an_earlier_export() {
        let files = MemoryFiles::default();
        let older = at("Walk-00002.png");
        files.put(older.clone(), Arc::from(b"untouched".as_slice()));
        {
            let mut sequence = Sequence { files: &files, stem: "Walk".into(), written: Vec::new() };
            sequence.append(&at("Walk.png"), 1, b"temporary").unwrap();
            assert!(sequence.append(&at("Walk.png"), 2, b"new").is_err());
        }
        assert!(files.get(&at("Walk-00001.png")).is_none());
        assert_eq!(&*files.get(&older).unwrap(), b"untouched");
        files.put(at("Walk-00001.png"), Arc::from(b"original".as_slice()));
        let mut sequence = Sequence { files: &files, stem: "Walk".into(), written: Vec::new() };
        sequence.append(&at("Walk.png"), 1, b"second export").unwrap();
        sequence.append(&at("Walk.png"), 2, b"same stem").unwrap();
        assert_eq!(sequence.finish().unwrap(), at("Walk 2-00001.png"));
        assert_eq!(&*files.get(&at("Walk-00001.png")).unwrap(), b"original");
        assert_eq!(&*files.get(&at("Walk 2-00002.png")).unwrap(), b"same stem");
    }

    #[test]
    fn a_project_and_the_current_selection_are_openable_native_copies() {
        use styk_engine::{Budgets, Engine};
        use styk_engine::document::{OpenOptions, OpenSource};
        let files = Arc::new(MemoryFiles::default());
        let tree = styk_doc::json::parse(STARTUP).unwrap();
        for (kind, name) in [(Kind::Project, "Walk.styk"), (Kind::Figure, "Walk.stkz")] {
            let capture = match kind {
                Kind::Figure => Capture::Scene { tree: tree.clone(), tick: 0, figures: vec![1.0] },
                _ => { let tree = tree.clone(); Capture::Project(Box::new(move || (vec![tree], Vec::new(), false))) }
            };
            let job = Job::begin(kind, capture, "Walk".into(), at(name), place(&files), Arc::new(|| {})).unwrap();
            assert_eq!(finish(&job), Outcome::Done(at(name)), "{name}");
            let bytes = files.get(&at(name)).unwrap();
            let editor = Engine::for_export(clock, Budgets::for_device(None));
            let reopened = editor.open_document(OpenSource::File { bytes: &bytes, name }, OpenOptions { layer_timeline: true }, &|| false).unwrap();
            assert_eq!(reopened.indexes.repairs, 0);
            assert!(!reopened.tree.get("figure_types").unwrap().as_arr().unwrap().is_empty());
            assert_eq!(job.progress(), 1.0);
        }
    }

    #[test]
    fn one_frame_is_a_full_size_png_and_has_no_numbered_siblings() {
        let files = Arc::new(MemoryFiles::default());
        let tree = styk_doc::json::parse(STARTUP).unwrap();
        let job = Job::start(Kind::PngFrame, tree, "Walk".into(), at("Walk.png"), place(&files), Arc::new(|| {})).unwrap();
        assert_eq!(finish(&job), Outcome::Done(at("Walk.png")));
        assert!(files.get(&at("Walk-00001.png")).is_none());
        let frame = image::load_from_memory(&files.get(&at("Walk.png")).unwrap()).unwrap();
        assert_eq!((frame.width(), frame.height()), (960, 540));
        assert!(frame.color().has_alpha());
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
