//! The camera monitor (`camera-monitor.mjs`): the frame on show as the scene camera frames it, small, in the camera's
//! Preview section.
//!
//! One worker of its own draws it with the CPU renderer (`styk_export::CpuExport`), so the stage's engine, frames and
//! GPU are never waited on or disturbed. It keeps the document open in an engine of its own for the revision it was
//! last given and opens it again only when a newer revision is asked for, at most once per [`SETTLE`] while edits keep
//! coming. Requests replace each other (only the newest is drawn); a picture carries the revision and frame it shows.
//! The worker and its engine are dropped with the monitor, which the interface holds only while the section shows.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use styk_doc::Value;

/// How long a newer revision waits for edits to stop before the document is opened again for it.
pub const SETTLE: Duration = Duration::from_millis(300);
/// The widest picture drawn, in pixels.
pub const MAX_WIDTH: u32 = 640;

/// One picture of the monitor: RGBA rows of `width` × `height`.
#[derive(Clone, Debug)]
pub struct Picture {
    pub revision: u64,
    pub tick: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    /// The canvas the picture frames, as the caption names it.
    pub canvas: [u32; 2],
}

struct Ask {
    tree: Value,
    name: String,
    revision: u64,
    tick: u32,
    width: u32,
}

/// The monitor's worker and its newest picture.
pub struct Monitor {
    asks: Sender<Ask>,
    latest: Arc<Mutex<Option<Picture>>>,
    asked: Option<(u64, u32, u32)>,
}

impl Monitor {
    /// Starts the worker. `wake` is called (from it) when a new picture is ready.
    pub fn start(wake: Arc<dyn Fn() + Send + Sync>) -> Monitor {
        let (asks, receiver) = channel::<Ask>();
        let latest = Arc::new(Mutex::new(None));
        let slot = latest.clone();
        let _ = std::thread::Builder::new().name("styk-camera-monitor".into()).spawn(move || work(&receiver, &slot, &*wake));
        Monitor { asks, latest, asked: None }
    }

    /// Asks for the frame `tick` of `revision` at `width` pixels. `tree` is the document as the session holds it (an
    /// `Arc` clone). Asking again for what was last asked does nothing; the worker draws only the newest ask.
    pub fn show(&mut self, tree: &Value, name: &str, revision: u64, tick: u32, width: u32) {
        let width = width.clamp(16, MAX_WIDTH);
        if self.asked == Some((revision, tick, width)) {
            return;
        }
        self.asked = Some((revision, tick, width));
        let _ = self.asks.send(Ask { tree: tree.clone(), name: name.to_string(), revision, tick, width });
    }

    /// The newest picture drawn.
    pub fn latest(&self) -> Option<Picture> {
        self.latest.lock().ok().and_then(|slot| slot.clone())
    }
}

/// The document as the worker holds it open.
struct Open {
    revision: u64,
    engine: styk_engine::Engine,
    frames: styk_engine::export::ExportFrames,
}

fn clock() -> f64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

fn work(asks: &Receiver<Ask>, latest: &Mutex<Option<Picture>>, wake: &dyn Fn()) {
    let mut open: Option<Open> = None;
    let mut opened_at = Instant::now() - SETTLE;
    while let Ok(mut ask) = asks.recv() {
        // Only the newest ask is drawn.
        while let Ok(newer) = asks.try_recv() {
            ask = newer;
        }
        if open.as_ref().is_none_or(|open| open.revision != ask.revision) {
            // Edits keep coming: wait for them to stop (or a newer ask) before opening the document again.
            let since = opened_at.elapsed();
            if open.is_some() && since < SETTLE {
                match asks.recv_timeout(SETTLE - since) {
                    Ok(newer) => {
                        ask = newer;
                        while let Ok(newer) = asks.try_recv() {
                            ask = newer;
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
            open = reopen(&ask).ok();
            opened_at = Instant::now();
        }
        let Some(document) = &open else { continue };
        if let Ok(picture) = draw(document, &ask) {
            if let Ok(mut slot) = latest.lock() {
                *slot = Some(picture);
            }
            wake();
        }
    }
}

fn reopen(ask: &Ask) -> Result<Open, String> {
    use styk_engine::{Budgets, Engine};
    let engine = Engine::for_export(clock, Budgets { picture_bytes: 16 << 20, ..Budgets::for_device(None) });
    let mut text = Vec::new();
    styk_doc::json::write(&ask.tree, &mut text);
    engine.open(&text, "json", &ask.name).map_err(|error| error.to_string())?;
    drop(text);
    let revision = engine.generation().map_or(0, |generation| generation.revision);
    let frames = engine.export_frames(revision)?;
    Ok(Open { revision: ask.revision, engine, frames })
}

fn draw(open: &Open, ask: &Ask) -> Result<Picture, String> {
    let generation = open.frames.generation().clone();
    let doc = &generation.prepared.doc;
    let (cw, ch) = (doc.canvas[0].max(1), doc.canvas[1].max(1));
    let width = ask.width.min(cw.max(16));
    let height = ((f64::from(width) * f64::from(ch) / f64::from(cw)).round() as u32).max(1);
    let settings = styk_export::Settings::new(width, height, styk_export::Smoothing::parse("edges").unwrap_or_else(|| styk_export::Smoothing::parse("none").expect("a smoothing")), styk_export::settings::MAX_PIXELS)?;
    let mut renderer = styk_export::FrameRenderer::Cpu(styk_export::CpuExport::new(settings, styk_export::TILE_SIDE));
    renderer.load_images(&open.engine, &open.frames)?;
    let tick = ask.tick.min(open.frames.ticks().saturating_sub(1));
    let started = Instant::now();
    let frame = loop {
        if let Some(frame) = open.frames.take(tick) {
            break frame;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the frame did not come".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let mut pixels = Vec::new();
    renderer.prepare_frame(&open.engine, &open.frames, &frame.list)?;
    renderer.frame_into(doc, &frame.list, frame.camera.as_ref(), true, &mut pixels)?;
    Ok(Picture { revision: ask.revision, tick, width, height, rgba: Arc::new(pixels), canvas: [cw, ch] })
}

/// The eyedropper's sample: the colour of the frame `tick` at document point `point`, read on a worker of its own from
/// the frame drawn with the CPU renderer (at most 2048 pixels a side). `wake` is called when the answer is in the
/// returned channel; a point outside the canvas answers `Err`.
pub fn sample(tree: Value, name: String, tick: u32, point: [f64; 2], wake: Arc<dyn Fn() + Send + Sync>) -> Receiver<Result<[u8; 3], String>> {
    let (send, receive) = channel();
    let _ = std::thread::Builder::new().name("styk-eyedropper".into()).spawn(move || {
        let answer = (|| {
            let ask = Ask { tree, name, revision: 0, tick, width: 1 };
            let open = reopen(&ask)?;
            let canvas = open.frames.generation().prepared.doc.canvas;
            let (cw, ch) = (f64::from(canvas[0].max(1)), f64::from(canvas[1].max(1)));
            if !(0.0..cw).contains(&point[0]) || !(0.0..ch).contains(&point[1]) {
                return Err("outside the canvas".to_string());
            }
            let width = (cw.min(2048.0 * cw / cw.max(ch))).round().max(1.0) as u32;
            let picture = draw(&open, &Ask { width, ..ask })?;
            let scale = f64::from(picture.width) / cw;
            let x = ((point[0] * scale) as u32).min(picture.width - 1);
            let y = ((point[1] * scale) as u32).min(picture.height - 1);
            let at = ((y * picture.width + x) * 4) as usize;
            Ok([picture.rgba[at], picture.rgba[at + 1], picture.rgba[at + 2]])
        })();
        let _ = send.send(answer);
        wake();
    });
    receive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monitor_draws_the_newest_frame_asked_small_and_of_the_canvas_shape() {
        let tree = styk_doc::json::parse(include_bytes!("../../../../tests/edit/startup.document.json")).unwrap();
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = woken.clone();
        let mut monitor = Monitor::start(Arc::new(move || {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }));
        monitor.show(&tree, "Blue", 1, 0, 240);
        let started = Instant::now();
        let picture = loop {
            if let Some(picture) = monitor.latest() {
                break picture;
            }
            assert!(started.elapsed() < Duration::from_secs(60), "a picture came");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!((picture.width, picture.height), (240, 135), "the 960 × 540 canvas, 240 wide");
        assert_eq!(picture.rgba.len(), 240 * 135 * 4);
        assert_eq!(picture.canvas, [960, 540]);
        assert!(woken.load(std::sync::atomic::Ordering::Relaxed) >= 1);
        // The same ask again draws nothing new.
        monitor.show(&tree, "Blue", 1, 0, 240);
        assert_eq!(monitor.asked, Some((1, 0, 240)));
    }

    /// The startup document has the default white background.
    const PROBE: [u8; 3] = [255, 255, 255];

    #[test]
    fn the_eyedropper_reads_the_frame_s_colour_and_refuses_outside_the_canvas() {
        let tree = styk_doc::json::parse(include_bytes!("../../../../tests/edit/startup.document.json")).unwrap();
        // The startup document's corner is its background.
        let corner = sample(tree.clone(), "Blue".into(), 0, [2.0, 2.0], Arc::new(|| {})).recv_timeout(Duration::from_secs(60)).unwrap();
        let rgb = corner.expect("a colour inside the canvas");
        // Two corners of the empty canvas are both its background: the same colour, read from the frame drawn.
        let other = sample(tree.clone(), "Blue".into(), 0, [957.0, 537.0], Arc::new(|| {})).recv_timeout(Duration::from_secs(60)).unwrap().expect("inside");
        assert_eq!(rgb, other);
        assert_eq!(rgb, PROBE, "the startup document's background");
        let outside = sample(tree, "Blue".into(), 0, [-5.0, 2.0], Arc::new(|| {})).recv_timeout(Duration::from_secs(60)).unwrap();
        assert!(outside.is_err());
    }
}
