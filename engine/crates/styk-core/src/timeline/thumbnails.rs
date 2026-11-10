//! Pictures of frames for the timeline (Simple mode's cards), made off the interface thread.
//!
//! One background lane owns a frame scheduler of its own (one worker) for the published document and asks it through
//! its thumbnail consumers (`frames::Consumer::Thumbnail`); the lane's thread draws each ready frame on the CPU at the
//! card's size. The stage's scheduler is never asked, so a card's picture never takes a turn from the stage's own.
//! Pictures are kept by document and frame, bounded in bytes (least recently shown go first); a picture of an older
//! revision stays on show until the new one lands, so an edit never blanks the cards.

use super::Thumbnail;
use crate::frames::{self, Consumer, FrameDocument, Frames, Inputs};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use styk_services::{Clock, Spawner, worker::Worker};

/// The picture's size: the card's 100 × 60 points at twice the pixels.
pub const WIDTH: u32 = 200;
pub const HEIGHT: u32 = 120;
/// The most bytes of pictures kept (about 130 cards).
pub const CACHE_BYTES: usize = 12 << 20;

struct Job {
    document: u64,
    revision: u64,
    epoch: u64,
    source: Arc<dyn FrameDocument>,
    ticks: Vec<u32>,
}
struct Done {
    document: u64,
    revision: u64,
    epoch: u64,
    pictures: Vec<(u32, Option<Arc<[u8]>>)>,
}

#[derive(Default)]
struct Signal {
    count: Mutex<u64>,
    changed: Condvar,
}
impl Signal {
    fn notify(&self) {
        *self.count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        self.changed.notify_all();
    }
    fn wait(&self, seen: u64, timeout: Duration) -> u64 {
        let count = self.count.lock().unwrap_or_else(|e| e.into_inner());
        let (count, _) = self.changed.wait_timeout_while(count, timeout, |count| *count == seen).unwrap_or_else(|e| e.into_inner());
        *count
    }
}

/// The lane's thread: its scheduler for the document it was last asked about, and the CPU raster.
struct Painter {
    spawner: Arc<dyn Spawner>,
    clock: Arc<dyn Clock>,
    signal: Arc<Signal>,
    frames: Option<(u64, Frames)>,
    raster: styk_raster::Raster,
    /// The document's pictures (Pivot backgrounds are pictures), decoded once per set of assets.
    images: Option<(usize, styk_raster::Images)>,
}
impl Painter {
    fn run(&mut self, job: Job) -> Done {
        let mut done = Done { document: job.document, revision: job.revision, epoch: job.epoch, pictures: Vec::new() };
        if self.frames.as_ref().is_none_or(|(document, _)| *document != job.document) {
            if let Some((_, mut old)) = self.frames.take() {
                old.close();
            }
            let signal = self.signal.clone();
            let config = frames::Config { workers: 1, cache_bytes: 16 << 20, lookahead_bytes: 1 << 20 };
            match Frames::new(job.document, job.revision, job.epoch, &job.source, config, self.spawner.as_ref(), self.clock.clone(), Arc::new(move || signal.notify())) {
                Ok(made) => self.frames = Some((job.document, made)),
                Err(_) => return done,
            }
        }
        let Some((_, scheduler)) = self.frames.as_mut() else { return done };
        if scheduler.revise(job.revision, job.epoch).is_err() {
            return done;
        }
        let Some(generation) = job.source.snapshot(job.revision, job.epoch) else { return done };
        let assets = Arc::as_ptr(&generation.assets) as usize;
        if self.images.as_ref().is_none_or(|(at, _)| *at != assets) {
            self.images = Some((assets, styk_raster::decode_all(&generation.prepared.doc, &generation.assets)));
        }
        let images = &self.images.as_ref().expect("decoded above").1;
        let inputs = Arc::new(Inputs { scene: styk_engine::frame_builder::Options { camera: true, clip_to_canvas: true, ..Default::default() } });
        let ticks: Vec<u32> = job.ticks.into_iter().take(frames::THUMBNAILS).collect();
        for (slot, tick) in ticks.iter().enumerate() {
            let _ = scheduler.request(Consumer::Thumbnail(slot as u8), f64::from(*tick), inputs.clone());
        }
        let mut left: Vec<usize> = (0..ticks.len()).collect();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut seen = 0;
        while !left.is_empty() && Instant::now() < deadline {
            left.retain(|&slot| {
                let mut picture = None;
                let status = scheduler.with_ready(Consumer::Thumbnail(slot as u8), |ready| {
                    let framing = styk_engine::thumbnails::card(&generation.prepared.doc, ready.camera.as_ref(), WIDTH, HEIGHT);
                    let view = styk_render::ViewParams {
                        matrix: framing.matrix,
                        artboard: framing.artboard,
                        clip_to_artboard: true,
                        clear: styk_engine::thumbnails::CARD,
                        zoom: framing.zoom,
                        pan: framing.pan,
                        stretch: 1.,
                        camera_view: true,
                        camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
                    };
                    let frame = self.raster.render(ready.list, images, &view, [WIDTH, HEIGHT]);
                    picture = Some(Arc::from(frame.straight()));
                });
                match status {
                    frames::Status::Ready => {
                        done.pictures.push((ticks[slot], picture));
                        false
                    }
                    frames::Status::Failed(_) | frames::Status::Evicted => {
                        done.pictures.push((ticks[slot], None));
                        false
                    }
                    _ => true,
                }
            });
            if !left.is_empty() {
                seen = self.signal.wait(seen, Duration::from_millis(40));
            }
        }
        for slot in 0..ticks.len() {
            let _ = scheduler.cancel(Consumer::Thumbnail(slot as u8));
        }
        done
    }
}
impl Drop for Painter {
    fn drop(&mut self) {
        if let Some((_, mut frames)) = self.frames.take() {
            frames.close();
        }
    }
}

struct Kept {
    revision: (u64, u64),
    picture: Thumbnail,
    used: u64,
}

/// The pictures the timeline shows, and the one lane that makes them.
pub struct Lane {
    worker: Option<Worker<Job, Done>>,
    kept: HashMap<(u64, u32), Kept>,
    bytes: usize,
    clock: u64,
    serial: u64,
    asked: Option<(u64, u64, u64)>,
}

impl Lane {
    pub fn start(spawner: Arc<dyn Spawner>, clock: Arc<dyn Clock>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Lane, styk_services::SpawnError> {
        let mut painter = Painter { spawner: spawner.clone(), clock, signal: Arc::default(), frames: None, raster: styk_raster::Raster::new(styk_raster::Edges::Smooth), images: None };
        let worker = Worker::start(spawner.as_ref(), "styk timeline thumbnails", move |job| painter.run(job), wake)?;
        Ok(Lane { worker: Some(worker), kept: HashMap::new(), bytes: 0, clock: 0, serial: 0, asked: None })
    }

    /// Takes what the lane made. True when a picture arrived.
    pub fn poll(&mut self) -> bool {
        let Some(done) = self.worker.as_ref().and_then(Worker::take) else { return false };
        self.asked = None;
        let mut changed = false;
        for (tick, picture) in done.pictures {
            let Some(rgba) = picture else { continue };
            self.serial += 1;
            self.clock += 1;
            let bytes = rgba.len();
            let kept = Kept { revision: (done.revision, done.epoch), picture: Thumbnail { id: self.serial, tick, width: WIDTH, height: HEIGHT, rgba }, used: self.clock };
            if let Some(old) = self.kept.insert((done.document, tick), kept) {
                self.bytes -= old.picture.rgba.len();
            }
            self.bytes += bytes;
            changed = true;
        }
        while self.bytes > CACHE_BYTES {
            let Some(oldest) = self.kept.iter().min_by_key(|(_, kept)| kept.used).map(|(key, _)| *key) else { break };
            if let Some(old) = self.kept.remove(&oldest) {
                self.bytes -= old.picture.rgba.len();
            }
        }
        changed
    }

    /// The pictures of `ticks` (the cards on show), the newest kept of each; asks for those of an older revision or
    /// not made yet, the frame on show first. `asking` is false while playing or scrubbing: nothing new is made then.
    pub fn shown(&mut self, document: u64, revision: (u64, u64), source: Option<&Arc<dyn FrameDocument>>, ticks: &[u32], current: Option<u32>, asking: bool) -> Vec<Option<Thumbnail>> {
        self.clock += 1;
        let clock = self.clock;
        let out = ticks
            .iter()
            .map(|tick| {
                self.kept.get_mut(&(document, *tick)).map(|kept| {
                    kept.used = clock;
                    kept.picture.clone()
                })
            })
            .collect();
        if asking && self.asked.is_none() && let Some(source) = source {
            let stale = |tick: &u32| self.kept.get(&(document, *tick)).is_none_or(|kept| kept.revision != revision);
            let mut wanted: Vec<u32> = current.filter(stale).into_iter().collect();
            wanted.extend(ticks.iter().copied().filter(|tick| Some(*tick) != current && stale(tick)));
            wanted.truncate(frames::THUMBNAILS);
            if !wanted.is_empty()
                && let Some(worker) = &self.worker
                && worker.submit(Job { document, revision: revision.0, epoch: revision.1, source: source.clone(), ticks: wanted }).is_ok()
            {
                self.asked = Some((document, revision.0, revision.1));
            }
        }
        out
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn pending(&self) -> bool {
        self.asked.is_some()
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.shutdown(Box::new(std::mem::take(&mut self.kept).into_values().map(|kept| kept.picture.rgba).collect::<Vec<_>>()));
        }
    }
}
