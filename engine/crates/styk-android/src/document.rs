//! The proof's document: a project file opened from bytes with `styk-engine`, what a host needs to show it, and its frames,
//! prepared on the engine's own threads. Replaced when the application core is bound (docs/ANDROID.md, "What a later task
//! replaces").
//!
//! The frames are the ones exports and frame thumbnails draw (`styk_engine::export::ExportFrames`: effects drawn, the
//! document's hidden layers hidden): the revision is pinned when the document opens, and every picture is decoded on the
//! engine's threads before the first frame is handed out, so a frame is never drawn without its pictures.
//!
//! Threads: [`Document::open`] decodes the file on the calling thread (the Kotlin API refuses Android's main thread). The
//! document then runs `workers` engine threads (`styk-engine-N`) until it is closed; closing it never waits for them (they
//! return at their next task and drop what they still hold there, never on the thread that closed it). A thread that panics
//! marks the document failed: every later call on it answers that failure.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use styk_engine::export::ExportFrames;
use styk_engine::{Budgets, DecodedImage, Engine, FrameData, Generation};

use crate::failure::{self, Failure};

/// What a host needs to show a document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    /// The canvas, in scene units.
    pub width: u32,
    pub height: u32,
    /// Frames the document plays (ticks of the timeline).
    pub frames: u32,
    pub fps: f64,
    pub figures: u32,
    pub images: u32,
}

impl Info {
    /// The record Kotlin reads (`DocumentInfo.fromNative`): width, height, frames, fps, figures, images.
    pub fn to_record(&self) -> [f64; 6] {
        [self.width as f64, self.height as f64, self.frames as f64, self.fps, self.figures as f64, self.images as f64]
    }
}

/// Engine threads alive, of every document (for the tests of what a closed document releases).
static ENGINE_THREADS: AtomicUsize = AtomicUsize::new(0);
/// Documents not yet freed.
static DOCUMENTS: AtomicUsize = AtomicUsize::new(0);

pub fn engine_threads() -> usize {
    ENGINE_THREADS.load(Ordering::SeqCst)
}

pub fn documents_alive() -> usize {
    DOCUMENTS.load(Ordering::SeqCst)
}

fn clock() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

pub struct Document {
    engine: Engine,
    frames: ExportFrames,
    info: Info,
    /// Set by an engine thread that panicked.
    failure: Arc<OnceLock<Failure>>,
    /// This document's engine threads still running.
    threads: Arc<AtomicUsize>,
}

impl Document {
    /// Decodes `bytes` (a `.styk`, `.piv`, `.stk`, `.stkz` or `.json` project: `extension` names which) on the calling thread
    /// and starts `workers` engine threads, which decode its pictures.
    pub fn open(bytes: &[u8], extension: &str, name: &str, workers: usize) -> Result<Document, Failure> {
        // The only picture consumer is this document's own frames (no stage of the engine's takes pictures from it).
        let engine = Engine::for_export(clock, Budgets::for_device(None));
        let opened = engine.open(bytes, &extension.to_ascii_lowercase(), name).map_err(|e| Failure::Error(e.to_string()))?;
        let frames = engine.export_frames(0).map_err(Failure::Error)?;
        let failure = Arc::new(OnceLock::new());
        let threads = Arc::new(AtomicUsize::new(0));
        for index in 0..workers.max(1) {
            let (worker, failure, alive) = (engine.clone(), failure.clone(), threads.clone());
            ENGINE_THREADS.fetch_add(1, Ordering::SeqCst);
            alive.fetch_add(1, Ordering::SeqCst);
            let spawned = std::thread::Builder::new().name(format!("styk-engine-{index}")).spawn(move || {
                if let Err(panic) = failure::catch(|| {
                    worker.work();
                    Ok(())
                }) {
                    let _ = failure.set(Failure::Panic(format!("an engine thread stopped: {}", panic.message())));
                    worker.note_worker_lost();
                    worker.stop();
                }
                drop(worker);
                alive.fetch_sub(1, Ordering::SeqCst);
                ENGINE_THREADS.fetch_sub(1, Ordering::SeqCst);
            });
            if let Err(error) = spawned {
                threads.fetch_sub(1, Ordering::SeqCst);
                ENGINE_THREADS.fetch_sub(1, Ordering::SeqCst);
                engine.stop();
                return Err(Failure::Error(format!("could not start an engine thread: {error}")));
            }
        }
        frames.decode_images();
        DOCUMENTS.fetch_add(1, Ordering::SeqCst);
        let info = Info {
            width: opened.canvas[0],
            height: opened.canvas[1],
            frames: frames.ticks(),
            fps: opened.fps,
            figures: opened.figures as u32,
            images: opened.images as u32,
        };
        Ok(Document { engine, frames, info, failure, threads })
    }

    pub fn info(&self) -> Info {
        self.info
    }

    /// The pinned document: its canvas, scene camera and pictures' layout.
    pub fn generation(&self) -> &Arc<Generation> {
        self.frames.generation()
    }

    /// This document's engine threads still running: a closed document's reach 0 soon after (they finish the task they are in).
    pub fn threads(&self) -> Arc<AtomicUsize> {
        self.threads.clone()
    }

    /// The failure an engine thread reported, if one did.
    pub fn check(&self) -> Result<(), Failure> {
        match self.failure.get() {
            Some(failure) => Err(failure.clone()),
            None => Ok(()),
        }
    }

    /// The last tick (a document with no frames has none: [`Document::open`] refuses it).
    fn clamp(&self, tick: u32) -> u32 {
        tick.min(self.info.frames.saturating_sub(1))
    }

    /// Asks the engine's threads for the frame of `tick`, and drops frames prepared for ticks asked for before and not taken.
    /// It is ready for [`Document::frame`] once its pictures are decoded and a thread prepared it.
    pub fn request(&self, tick: u32) {
        self.frames.forget();
        self.frames.prefetch([self.clamp(tick)]);
    }

    /// The frame of `tick` once a thread prepared it (it is then handed over: the next call for the same tick needs a new
    /// [`Document::request`]); `None` while a thread prepares it or decodes the document's pictures. Never evaluates a frame
    /// on the calling thread.
    pub fn frame(&self, tick: u32) -> Result<Option<Arc<FrameData>>, Failure> {
        self.check()?;
        let tick = self.clamp(tick);
        // `take` evaluates on the calling thread a tick nobody asked for: it is called only for a prepared one.
        if self.frames.ready(tick).is_some() {
            return Ok(self.frames.take(tick));
        }
        Ok(None)
    }

    /// Waits up to `timeout` for the frame of `tick` (tests and tools; the stage polls [`Document::frame`] instead).
    pub fn frame_blocking(&self, tick: u32, timeout: Duration) -> Result<Arc<FrameData>, Failure> {
        let started = Instant::now();
        self.request(tick);
        loop {
            if let Some(frame) = self.frame(tick)? {
                return Ok(frame);
            }
            // Pictures wait under a budget until a renderer takes them; a caller with no renderer lets them go.
            drop(self.take_pictures(usize::MAX));
            if started.elapsed() > timeout {
                return Err(Failure::Error(format!("the frame of tick {tick} was not prepared within {} ms", timeout.as_millis())));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Decoded pictures not yet handed to a renderer, up to `max_bytes` of pixels (at least one).
    pub fn take_pictures(&self, max_bytes: usize) -> Vec<Arc<DecodedImage>> {
        self.frames.take_images(max_bytes)
    }

    /// Pictures still being decoded or decoded and not yet taken: a renderer that took every one so far draws the frame
    /// whole once this is 0.
    pub fn pictures_pending(&self) -> usize {
        self.frames.images_pending()
    }

    /// Decodes every picture again, for a renderer that has none of them (a new graphics device, the CPU after the GPU).
    /// Frames wait for them as they did when the document opened.
    pub fn redecode_pictures(&self) {
        self.frames.decode_images();
    }

    /// A failure on purpose, for the tests of how failures reach Kotlin: an engine thread panics (it is reported on the next
    /// call). For a panic on the calling thread and a refused file the binding needs no help.
    pub fn fail_on_engine_thread(&self) {
        self.engine.spawn(|_| panic!("a test asked an engine thread to fail"));
    }
}

impl Drop for Document {
    fn drop(&mut self) {
        // The threads return at their next task; what they hold is dropped there.
        self.engine.stop();
        DOCUMENTS.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn fixture(path: &str) -> Vec<u8> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        std::fs::read(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    #[test]
    fn a_project_opens_from_bytes_and_reports_what_a_host_shows() {
        // What each file holds: the same numbers the instrumented test states on a device (DocumentTest.kt).
        let info = |width, height, frames, fps, figures, images| Info { width, height, frames, fps, figures, images };
        let cases = [
            ("engine/tests/containers/project-images.styk", "styk", info(960, 540, 1, 24.0, 1, 1)),
            ("engine/crates/styk-piv/tests/fixtures/modern-media.piv", "piv", info(800, 600, 65539, 33.0, 5, 1)),
            ("engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json", "json", info(800, 400, 1, 24.0, 3, 0)),
            ("engine/crates/styk-eval/tests/fixtures/drawlist/drawing-cel.json", "json", info(960, 540, 1, 24.0, 1, 0)),
            ("engine/crates/styk-eval/tests/fixtures/spatial/mesh-instances.json", "json", info(960, 540, 5, 24.0, 1, 0)),
            ("engine/crates/styk-eval/tests/fixtures/generators/smoke.json", "json", info(960, 540, 20, 24.0, 3, 0)),
            ("engine/crates/styk-eval/tests/fixtures/generators/explosions.json", "json", info(960, 540, 26, 24.0, 5, 0)),
            ("engine/crates/styk-eval/tests/fixtures/vfx/pose-native.json", "json", info(960, 540, 19, 24.0, 2, 0)),
        ];
        for (path, extension, expected) in cases {
            let document = Document::open(&fixture(path), extension, "fixture", 2).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert_eq!(document.info(), expected, "{path}");
            // The canvas and the frames are the document's own.
            assert_eq!([expected.width, expected.height], document.generation().prepared.doc.canvas, "{path}");
            assert_eq!(expected.frames, document.generation().playable_ticks(), "{path}");
            let last = expected.frames - 1;
            assert_eq!(document.frame_blocking(last, Duration::from_secs(30)).unwrap().tick as u32, last, "{path}");
            assert_eq!(document.info().to_record(), [expected.width as f64, expected.height as f64, expected.frames as f64, expected.fps, expected.figures as f64, expected.images as f64]);
        }
    }

    #[test]
    fn a_file_the_engine_cannot_read_is_an_error_with_the_engines_message() {
        let error = Document::open(b"not a project", "styk", "broken", 1).err().expect("refused");
        assert!(!error.is_panic() && !error.message().is_empty(), "{error:?}");
        let error = Document::open(b"{}", "doc", "unknown", 1).err().expect("refused");
        assert_eq!(error.message(), "Unsupported file type .doc");
    }

    #[test]
    fn a_panic_on_an_engine_thread_fails_the_document_and_closing_it_ends_its_threads() {
        let document = Document::open(&fixture("engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json"), "json", "fixture", 2).unwrap();
        document.fail_on_engine_thread();
        let started = Instant::now();
        let failure = loop {
            if let Err(failure) = document.check() {
                break failure;
            }
            assert!(started.elapsed() < Duration::from_secs(10), "the panic was not reported");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(failure.is_panic() && failure.message().contains("a test asked an engine thread to fail"), "{failure:?}");
        assert!(document.frame(0).is_err(), "every later call answers the failure");
        // A thread that fails stops the engine: the document's other threads end too.
        let threads = document.threads();
        wait_until(|| threads.load(Ordering::SeqCst) == 0, "the failed document's threads did not end");
        drop(document);

        // An ordinary document's threads end when it is closed.
        let document = Document::open(&fixture("engine/crates/styk-eval/tests/fixtures/drawlist/outlined-text.json"), "json", "fixture", 3).unwrap();
        let threads = document.threads();
        assert_eq!(threads.load(Ordering::SeqCst), 3);
        drop(document);
        wait_until(|| threads.load(Ordering::SeqCst) == 0, "a closed document's threads did not end");
    }

    fn wait_until(done: impl Fn() -> bool, message: &str) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(10), "{message}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
