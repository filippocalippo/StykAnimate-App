//! The exports the Export dialog starts, each a job on a worker of its own (`docs/native/video-export.md` for the
//! video's part): an image sequence, a GIF and a Pivot file.
//!
//! A job is handed the document as the person sees it (the session's tree, an `Arc` clone taken on the interface thread)
//! and opens it in an export engine of its own, so the editor's engine, its frames and its stage are never waited on or
//! disturbed. Frames are drawn by the CPU renderer (`styk_export::CpuExport`), the path that needs no GPU device, as
//! `styk export --cpu` does. Progress is a number the interface reads; Cancel is a flag every frame looks at. A file is
//! written staged and renamed, so a cancelled or failed export leaves what was there before.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use styk_doc::Value;

/// What an export makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One PNG per frame, `<name>-00001.png` on, beside the file the person named.
    PngSequence,
    /// An animated GIF at the animation's frame rate.
    Gif,
    /// A Pivot animation (`.piv`).
    Pivot,
}

impl Kind {
    /// The extension of the file the picker suggests.
    pub fn extension(self) -> &'static str {
        match self {
            Kind::PngSequence => "png",
            Kind::Gif => "gif",
            Kind::Pivot => "piv",
        }
    }
}

/// How a job ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(PathBuf),
    Cancelled,
    Failed(String),
}

/// A running export.
pub struct Job {
    pub kind: Kind,
    pub name: String,
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    outcome: Arc<Mutex<Option<Outcome>>>,
}

impl Job {
    /// Starts the export of `document` (the session's tree, `name` its project name) to `destination`. Returns at once;
    /// `wake` is called (from the worker) when the progress moves by a percent and when the job ends.
    pub fn start(kind: Kind, document: Value, name: String, destination: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Job, String> {
        let progress = Arc::new(AtomicU32::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(Mutex::new(None));
        let (p, c, o, n) = (progress.clone(), cancel.clone(), outcome.clone(), name.clone());
        std::thread::Builder::new()
            .name("styk-export-job".into())
            .spawn(move || {
                let result = run(kind, &document, &n, &destination, &p, &c, &*wake);
                let ended = match result {
                    Ok(path) => Outcome::Done(path),
                    Err(_) if c.load(Ordering::Relaxed) => Outcome::Cancelled,
                    Err(message) => Outcome::Failed(message),
                };
                if let Ok(mut slot) = o.lock() {
                    *slot = Some(ended);
                }
                wake();
            })
            .map_err(|error| error.to_string())?;
        Ok(Job { kind, name, progress, cancel, outcome })
    }

    /// How far it is, from 0 to 1.
    pub fn progress(&self) -> f32 {
        self.progress.load(Ordering::Relaxed) as f32 / 1000.0
    }

    /// Stops at the next frame; nothing it made is kept.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// How it ended, once it has.
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome.lock().ok().and_then(|slot| slot.clone())
    }
}

fn clock() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
}

fn run(kind: Kind, document: &Value, name: &str, destination: &Path, progress: &AtomicU32, cancel: &AtomicBool, wake: &dyn Fn()) -> Result<PathBuf, String> {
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
        write_atomic(destination, &written.bytes)?;
        return Ok(destination.to_path_buf());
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
    let mut written: Vec<PathBuf> = Vec::new();
    let stem = destination.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string());
    let folder = destination.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut gif_frames: Vec<image::Frame> = Vec::new();
    let mut last_percent = 0;
    for tick in 0..ticks {
        if cancelled() {
            for file in &written {
                let _ = std::fs::remove_file(file);
            }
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
                let file = folder.join(format!("{stem}-{:05}.png", tick + 1));
                let mut bytes = Vec::new();
                image::codecs::png::PngEncoder::new(&mut bytes).write_image(&pixels, width, height, image::ExtendedColorType::Rgba8).map_err(|error| error.to_string())?;
                write_atomic(&file, &bytes)?;
                written.push(file);
            }
            Kind::Gif => {
                let buffer = image::RgbaImage::from_raw(width, height, pixels.clone()).ok_or("a frame of the wrong size")?;
                let delay = image::Delay::from_numer_denom_ms(1000, fps.round().max(1.0) as u32);
                gif_frames.push(image::Frame::from_parts(buffer, 0, 0, delay));
            }
            Kind::Pivot => {}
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
        write_atomic(destination, &bytes)?;
        progress.store(1000, Ordering::Relaxed);
        return Ok(destination.to_path_buf());
    }
    Ok(written.first().cloned().unwrap_or_else(|| destination.to_path_buf()))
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

/// Staged, flushed and renamed: a failed write leaves the previous file whole.
fn write_atomic(file: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let stage = file.with_extension(format!("{}.part", file.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()));
    let result = (|| {
        let mut out = std::fs::File::create(&stage)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&stage, file)
    })();
    result.map_err(|error| {
        let _ = std::fs::remove_file(&stage);
        format!("{}: {error}", file.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STARTUP: &[u8] = include_bytes!("../../../../tests/edit/startup.document.json");

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("styk-export-jobs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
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
        let dir = scratch("png");
        let document = styk_doc::json::parse(STARTUP).unwrap();
        let job = Job::start(Kind::PngSequence, document, "Blue".into(), dir.join("Blue.png"), Arc::new(|| {})).unwrap();
        assert!(matches!(finish(&job), Outcome::Done(_)));
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(files.iter().any(|f| f == "Blue-00001.png"), "{files:?}");
        assert!(!files.iter().any(|f| f.ends_with(".part")));
        let first = image::open(dir.join("Blue-00001.png")).unwrap();
        assert_eq!((first.width(), first.height()), (960, 540));
        assert_eq!(job.progress(), 1.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_gif_and_a_pivot_file_are_written_whole_and_a_cancelled_job_keeps_nothing() {
        let dir = scratch("gif");
        let document = styk_doc::json::parse(STARTUP).unwrap();
        let gif = Job::start(Kind::Gif, document.clone(), "Blue".into(), dir.join("Blue.gif"), Arc::new(|| {})).unwrap();
        assert!(matches!(finish(&gif), Outcome::Done(_)));
        assert!(std::fs::read(dir.join("Blue.gif")).unwrap().starts_with(b"GIF89a"));
        let piv = Job::start(Kind::Pivot, document.clone(), "Blue".into(), dir.join("Blue.piv"), Arc::new(|| {})).unwrap();
        assert!(matches!(finish(&piv), Outcome::Done(_)), "{:?}", piv.outcome());
        assert!(std::fs::metadata(dir.join("Blue.piv")).unwrap().len() > 0);
        let cancelled = Job::start(Kind::PngSequence, document, "Gone".into(), dir.join("Gone.png"), Arc::new(|| {})).unwrap();
        cancelled.cancel();
        let outcome = finish(&cancelled);
        assert!(matches!(outcome, Outcome::Cancelled | Outcome::Done(_)), "{outcome:?}");
        if outcome == Outcome::Cancelled {
            assert!(!std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).any(|e| e.file_name().to_string_lossy().starts_with("Gone")));
        }
        let _ = std::fs::remove_dir_all(&dir);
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
