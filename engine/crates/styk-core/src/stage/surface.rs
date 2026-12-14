//! The stage as its widget uses it (`docs/native/stage.md`, "The stage widget"): one document's [`Host`], its
//! [`Painter`] and the input policy that turns pointer, wheel, key, pen and size reports into navigation.
//!
//! The widget in `styk-ui` is glue. It reports what happened (a [`Event`], the size and density of its place) and
//! calls three entry points on the render path: [`Surface::prepare`] (after the previous frame's encoder was
//! submitted), [`Surface::present`] (recording into the widget's pass) and [`Surface::moving`]. Everything it
//! would otherwise decide lives here: pan or zoom for a wheel, line or pixel units, which presses the stage keeps,
//! when a frame is requested and what is shown while one is pending.
//!
//! **One thread.** A surface is shared by the core (which runs [`Event`]s from `Core::dispatch`) and the widget's
//! render path, both on the interface thread, so its lock is never contended; it is only ever taken with `try_lock`,
//! and a call that finds it taken does nothing (D7: the interface never waits on a lock). The paint worker never
//! touches it: it exchanges single owned pointers with the [`Painter`] (`docs/native/stage.md`).

use super::event::{Cursor, Error, Event, Gestures, GpuId, HandleLook, Outcome};

/// The smallest a joint is drawn, in logical pixels across (today's `minDiameter`).
const MIN_DIAMETER: u16 = 4;
/// Above this many joints a frame is dense (today's `DENSE_HANDLE_BUDGET`).
const DENSE_BUDGET: u32 = 12_000;
use super::input::{InputResult, Navigation};
use super::progress::Progress;
use super::{Host, PaintError, PaintLimits, PaintStatus, Painter, Viewport};
use crate::engine::{SceneOptions, wgpu};
use crate::frames;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use styk_services::input::{InputEvent, InputQueue, Modifiers};
use styk_services::{Clock, Spawner};

/// What `prepare`, `present` and the events did, in order, for the headless test of the contract.
#[cfg(feature = "testing")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Observe,
    Attach,
    Request,
    Flush,
    Update,
    Present,
}

/// The shared state of one document's stage.
pub struct Surface {
    inner: Mutex<Inner>,
    progress: Arc<Progress>,
}

struct Inner {
    host: Host,
    painter: Option<Painter>,
    cpu_shown: Option<Arc<super::cpu::Shown>>,
    gpu: Option<GpuId>,
    spawner: Arc<dyn Spawner>,
    clock: Arc<dyn Clock>,
    progress: Arc<Progress>,
    input: Option<InputQueue>,
    /// Why the paint worker could not start. Kept until a new graphics context is the recovery (never retried by itself).
    fault: Option<PaintError>,
    limits: PaintLimits,
    gestures: Gestures,
    navigation: Navigation,
    tick: f64,
    quality: f64,
    samples: u8,
    scene: SceneOptions,
    /// The host's demand is not yet known to the painter (a view, size, tick or painter changed).
    dirty: bool,
    /// When the oldest demand not yet on show was made, on the stage's clock, in milliseconds: what the developer
    /// tools read as the time from a demand to its picture.
    asked: Option<f64>,
    status: PaintStatus,
    closed: bool,
    transport: Option<crate::timeline::transport::Demand>,
    encoded: Option<crate::timeline::transport::Demand>,
    submitted: Option<crate::timeline::transport::Demand>,
    /// The figures a drag moves, drawn moved by these offsets until the document holds the move: cleared by the next
    /// revision once the drag let go of them ([`Surface::release_translations`]), so no frame shows them twice or not at all.
    release_translations: bool,
    /// The edit epoch of the records the frames are made from.
    epoch: u64,
    switches: super::Switches,
    /// Playback is running (from its first frame to `end_transport`).
    playing: bool,
    /// The document's selection, for the handles: the figure, the figures, the joint; its locked layers and focus.
    selection: (Option<u32>, Vec<u32>, i32, Vec<String>, Option<Vec<String>>),
    /// Build is open: only the bound figure's handles show, its static joints too while Static handles is on.
    build: Option<bool>,
    /// The canvas settings the joints are drawn with (Show unselected, Auto size, Handle radius).
    look: HandleLook,
    /// The last picture's frame was dense, and whether that was announced for this document yet.
    dense: (bool, bool),
    #[cfg(feature = "testing")]
    calls: Vec<Call>,
}

/// The stage's own numbers, read by [`Surface::measures`].
#[cfg(feature = "devtools")]
#[derive(Clone, Debug)]
pub struct Measures {
    /// The frame scheduler's cache and queue.
    pub frames: Option<frames::Stats>,
    /// How long the picture on show took the paint worker, GPU completion included.
    pub paint_ms: Option<f64>,
    /// When the picture now being painted was asked for, on the stage's clock, in milliseconds.
    pub asked: Option<f64>,
    /// The stage's clock now, in milliseconds.
    pub now: f64,
    pub status: PaintStatus,
    /// Whether the paint worker is running.
    pub painter: bool,
    pub quality: f64,
    pub samples: u8,
    /// What the picture on show was painted for: a new one shows when it changes.
    pub shown: Option<super::PaintKey>,
}

impl Surface {
    /// `host` is composed by the document's owner (the frame scheduler, the injected spawner and clock); its scheduler
    /// wakes through `progress.wake()`, as do the painter and the input queue. The painter is created later, by
    /// [`Surface::prepare`], on the device the toolkit hands over.
    pub fn new(host: Host, spawner: Arc<dyn Spawner>, clock: Arc<dyn Clock>, progress: Arc<Progress>, limits: PaintLimits) -> Surface {
        Surface {
            progress: progress.clone(),
            inner: Mutex::new(Inner {
                host,
                painter: None,
                cpu_shown: None,
                gpu: None,
                spawner,
                clock,
                progress,
                input: None,
                fault: None,
                limits,
                gestures: Gestures::default(),
                navigation: Navigation::default(),
                tick: 0.0,
                quality: 1.0,
                samples: 4,
                // Editing shows the canvas itself; only playback looks through the scene camera (`transport_frame`).
                scene: SceneOptions { camera: false, clip_to_canvas: false, ..SceneOptions::default() },
                dirty: true,
                asked: None,
                status: PaintStatus::Pending,
                closed: false,
                transport: None,
                encoded: None,
                submitted: None,
                release_translations: false,
                epoch: 0,
                switches: super::Switches::default(),
                playing: false,
                selection: (None, Vec::new(), -1, Vec::new(), None),
                build: None,
                look: HandleLook::default(),
                dense: (false, false),
                #[cfg(feature = "testing")]
                calls: Vec::new(),
            }),
        }
    }

    /// What the stage and its frame scheduler measure, for the developer tools: one short `try_lock`, `None` while
    /// another thread holds the stage. Nothing is measured for it: these are the numbers the owners keep anyway.
    #[cfg(feature = "devtools")]
    pub fn measures(&self) -> Option<Measures> {
        self.with(|inner| Measures {
            frames: inner.host.frames().stats(),
            paint_ms: inner.painter.as_ref().and_then(|painter| painter.paint_ms()),
            asked: inner.asked,
            now: inner.clock.now().as_secs_f64() * 1000.0,
            status: inner.status.clone(),
            painter: inner.painter.is_some(),
            quality: inner.quality,
            samples: inner.samples,
            shown: inner.painter.as_ref().and_then(Painter::shown_key).cloned(),
        })
    }

    /// The developer tools' live parameters: the picture's resolution and its multisampling, applied to the next
    /// demand. Playback quality sets both again when it changes.
    #[cfg(feature = "devtools")]
    pub fn tune(&self, quality: Option<f64>, samples: Option<u8>) {
        self.with(|inner| {
            if let Some(quality) = quality.filter(|q| q.is_finite()) {
                inner.quality = quality.clamp(0.25, 1.0);
            }
            if let Some(samples) = samples.filter(|s| matches!(s, 1 | 4)) {
                inner.samples = samples;
            }
            inner.dirty = true;
        });
    }

    fn with<R>(&self, run: impl FnOnce(&mut Inner) -> R) -> Option<R> {
        let mut inner: MutexGuard<'_, Inner> = match self.inner.try_lock() {
            Ok(inner) => inner,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        Some(run(&mut inner))
    }

    /// The canvas settings the joints are drawn with; a change asks for the frame again.
    pub fn set_handle_look(&self, look: HandleLook) {
        self.with(|inner| {
            if inner.look != look {
                inner.look = look;
                if inner.handle_request() { inner.request(); }
            }
        });
    }
    pub fn handle_look(&self) -> Option<HandleLook> { self.with(|inner| inner.look) }
    /// The frame on show became dense for the first time on this stage while Show unselected is on: true once, so the
    /// person is told why the figures not selected show their origin only (today's `app.denseFrameShowsOrigins`).
    pub fn take_dense_notice(&self) -> bool {
        self.with(|inner| {
            let tell = inner.dense.0 && !inner.dense.1 && inner.look.show_unselected;
            if tell { inner.dense.1 = true; }
            tell
        }).unwrap_or(false)
    }
    pub fn gestures(&self) -> Option<Gestures> { self.with(|inner| inner.gestures) }
    pub fn set_gestures(&self, gestures: Gestures) {
        self.with(|inner| inner.gestures = gestures);
    }
    /// Playback metadata only. The frame scheduler retains and prepares every lookahead packet.
    pub fn prepare_playback(&self, start: u32, range: std::ops::Range<u32>, looping: bool, startup: bool, fps: f64) -> Result<bool, frames::Error> {
        self.with(|inner| {
            if !inner.playing {
                // Playback has its own lookahead: the frames built around a still playhead stop taking workers.
                inner.playing = true;
                inner.handle_request();
                for slot in 0..frames::NEARBY { let _ = inner.host.frames_mut().cancel(frames::Consumer::Nearby(slot as u8)); }
            }
            let mut scene = inner.scene.clone(); scene.camera = true; scene.clip_to_canvas = true; scene.handles = None; scene.onions.clear();
            let frames = inner.host.frames_mut();
            frames.lookahead(start, range.clone(), looping, frames::LOOKAHEAD, frames::Config::default().lookahead_bytes, Arc::new(frames::Inputs { scene }))?;
            let mut compile = 0.;
            match frames.with_ready(frames::Consumer::Playback(0), |ready| compile = f64::from(ready.prepare_ms)) {
                frames::Status::Failed(error) => return Err(error), frames::Status::Ready => {}, _ => return Ok(false),
            }
            let count = if startup { crate::timeline::transport::startup_frames(fps, compile, 4).min(range.end.saturating_sub(start) as usize) } else { 1 };
            for index in 0..count { match frames.with_ready(frames::Consumer::Playback(index as u8), |_| {}) {
                frames::Status::Failed(error) => return Err(error), frames::Status::Ready => {}, _ => return Ok(false),
            } }
            Ok(true)
        }).unwrap_or(Ok(false))
    }
    pub fn playback_quality(&self, quality: crate::settings::PlaybackQuality) {
        self.with(|inner| {
            use crate::settings::PlaybackQuality::*;
            inner.quality = match quality { Normal | Auto => 1., Medium => 0.75, Low => 0.5, Draft => 0.25 };
            inner.samples = if inner.quality == 1. { 4 } else { 1 };
            inner.dirty = true;
        });
    }
    /// Only the paced transport releases a frame to the painter. No speculative packet changes the picture on show.
    pub fn transport_frame(&self, demand: crate::timeline::transport::Demand) {
        self.with(|inner| {
            inner.transport = Some(demand); inner.scene.camera = true; inner.scene.clip_to_canvas = true;
            if !inner.playing {
                // Playback has its own lookahead: the frames built around a still playhead stop taking workers.
                for slot in 0..frames::NEARBY { let _ = inner.host.frames_mut().cancel(frames::Consumer::Nearby(slot as u8)); }
            }
            inner.playing = true;
            inner.handle_request();
            inner.tick = demand.tick; inner.dirty = true; inner.request();
        });
    }
    /// The front end submitted the frame [`Surface::present`] last recorded into (a window's frame was drawn): the
    /// playback picture in it is acknowledged now, so the transport takes it on its next turn instead of after the next
    /// [`Surface::prepare`] and another turn (two turns from demand to the next demand instead of three: at a 60 Hz
    /// refresh three were longer than a frame of a 21 fps animation). A front end that never calls this keeps the
    /// acknowledgement at `prepare`.
    pub fn submitted(&self) {
        self.with(|inner| {
            if let Some(demand) = inner.encoded.take() {
                if inner.transport == Some(demand) { inner.submitted = Some(demand); inner.progress.notify(); }
            }
        });
    }
    pub fn take_submission(&self) -> Option<crate::timeline::transport::Demand> { self.with(|inner| {
        let submitted = inner.submitted.take();
        if submitted.is_some() && inner.transport == submitted { inner.transport = None; inner.encoded = None; }
        submitted
    }).flatten() }
    pub fn end_transport(&self) {
        self.with(|inner| {
            inner.transport = None; inner.encoded = None; inner.submitted = None;
            inner.quality = 1.; inner.samples = 4; inner.scene.camera = false; inner.scene.clip_to_canvas = false;
            inner.playing = false;
            inner.handle_request();
            for slot in 0..frames::LOOKAHEAD { let _ = inner.host.frames_mut().cancel(frames::Consumer::Playback(slot as u8)); }
            inner.dirty = true;
        });
    }
    /// The document was republished at `revision`, with its records as they were at edit `epoch`. A republication of
    /// the content on show (the playhead moved, nothing was edited) changes no frame: the picture on its way stays valid
    /// and nothing is asked again. A drag edits the records without a new revision: a new epoch is new frames.
    pub fn revise(&self, revision: u64, epoch: u64) {
        self.with(|inner| {
            if inner.host.frames().revision() == revision && inner.epoch == epoch {
                return;
            }
            if inner.host.frames().revision() == revision {
                let _ = inner.host.frames_mut().republish();
            } else {
                let _ = inner.host.frames_mut().revise(revision, 0);
            }
            inner.epoch = epoch;
            inner.dirty = true;
            if std::mem::take(&mut inner.release_translations) {
                inner.scene.translations.clear();
                inner.scene.shown = None;
            }
        });
    }

    /// Draws these figures moved by these offsets in document units (a figure drag before it is committed): a new frame,
    /// no document edit. An empty list ends the preview at once.
    pub fn set_translations(&self, translations: Vec<(u32, [f64; 2])>) {
        self.with(|inner| {
            inner.release_translations = false;
            if inner.scene.translations != translations {
                inner.scene.translations = translations;
                inner.dirty = true;
                inner.request();
            }
        });
    }

    /// Draws the editing session's frame on show (a joint being posed) instead of the document at the playhead.
    pub fn set_shown(&self, shown: Option<crate::engine::Shown>) {
        self.with(|inner| {
            inner.release_translations = false;
            if inner.scene.shown != shown {
                inner.scene.shown = shown;
                inner.dirty = true;
                inner.request();
            }
        });
    }

    /// The drag was committed: what it drew moved (offsets, the session's frame) ends with the next revision, the one
    /// that holds the edit, so no frame shows it twice or not at all.
    pub fn release_translations(&self) {
        self.with(|inner| inner.release_translations = !inner.scene.translations.is_empty() || inner.scene.shown.is_some());
    }

    /// The onion skins drawn behind the frame on show ([`super::onion::plan`]): a new list is a new frame. Playback never
    /// draws them (its frames are made from their own inputs).
    pub fn set_onions(&self, onions: Vec<crate::engine::Onion>) {
        self.with(|inner| {
            if inner.scene.onions != onions {
                inner.scene.onions = onions;
                inner.dirty = true;
                inner.request();
            }
        });
    }

    /// The document's selection, which the handles show.
    /// `locked` and `focus` are the layers whose figures take no presses (as the pick has them): no handles there.
    pub fn set_selection(&self, uid: Option<u32>, uids: &[u32], joint: i32, locked: &[String], focus: Option<&[String]>) {
        self.with(|inner| {
            if inner.selection.0 != uid || inner.selection.1 != uids || inner.selection.2 != joint || inner.selection.3 != locked || inner.selection.4.as_deref() != focus {
                inner.selection = (uid, uids.to_vec(), joint, locked.to_vec(), focus.map(<[String]>::to_vec));
                if inner.handle_request() {
                    inner.request();
                }
            }
        });
    }

    /// Build is open (`Some`, with whether static joints show) or not: the handles follow it.
    pub fn set_build(&self, build: Option<bool>) {
        self.with(|inner| {
            if inner.build != build {
                inner.build = build;
                if inner.handle_request() {
                    inner.request();
                }
            }
        });
    }

    /// The frame of the animation the stage asks for (the picture follows it).
    pub fn tick(&self) -> Option<f64> {
        self.with(|inner| inner.tick)
    }

    /// The header's switches as they are.
    pub fn switches(&self) -> super::Switches {
        self.with(|inner| inner.switches).unwrap_or_default()
    }

    /// The joint handles over the picture on show, placed at that picture's view, so they never lag the figures they
    /// belong to. None while the picture is a camera view (playback) or the Joints switch is off.
    pub fn marks(&self) -> Vec<super::Mark> {
        self.with(|inner| inner.marks_in(None)).unwrap_or_default()
    }

    /// Just one selected figure's handles; no allocation proportional to the other figures in the frame.
    pub fn marks_for(&self, uid: u32) -> Vec<super::Mark> {
        self.with(|inner| inner.marks_in(Some(uid))).unwrap_or_default()
    }

    /// The camera's view of the picture on show, its corners in stage pixels (the canvas when the scene has no camera).
    pub fn camera_corners(&self) -> Option<[[f32; 2]; 4]> {
        self.with(|inner| inner.painter.as_ref().and_then(|painter| painter.camera_corners(inner.host.canvas()))).flatten()
    }

    /// The canvas in document units.
    pub fn canvas(&self) -> Option<[u32; 2]> {
        self.with(|inner| inner.host.canvas())
    }

    /// Runs one event. Navigation changes the view and demands the frame it needs.
    pub fn event(&self, event: Event) -> Result<Outcome, Error> {
        self.with(|inner| inner.event(event)).ok_or(Error::Unavailable)?
    }

    /// The render path, first half: the size and density of the widget's place, the graphics context, then the
    /// scheduler's progress and the painter's newest picture. Called after the previous frame's encoder was
    /// submitted, so the picture it takes in is never one the GPU is still drawing.
    pub fn prepare(&self, place: Place, gpu: Gpu<'_>) {
        self.with(|inner| inner.prepare(place, gpu));
    }

    /// The stage's newest frame drawn on the CPU, as straight RGBA at the stage's backing size (`stage::cpu`): what a stage
    /// with no graphics device shows, and what a test compares a device's picture with. `None` until the frame scheduler has
    /// the frame the stage asked for. Rasterizes on the calling thread.
    pub fn cpu_picture(&self, kept: &mut super::CpuPictures) -> Option<(Vec<u8>, [u32; 2])> {
        self.with(|inner| if inner.closed { None } else { super::cpu::picture(&inner.host, kept) }).flatten()
    }

    /// The render path of a stage with no graphics device (a CPU backend, a test's surface in memory): the place's size
    /// and density, the newest frame demanded and the scheduler flushed, so the view, picking and drags work as with a
    /// device. Nothing is painted here (docs/ANDROID.md, "The Kotlin API").
    pub fn prepare_cpu(&self, place: Place) {
        self.with(|inner| {
            if !inner.closed && inner.place(place) {
                if inner.dirty {
                    inner.request();
                    // No GPU painter: the frame ticket is now with the CPU backend.
                    inner.dirty = false;
                    inner.status = PaintStatus::Pending;
                }
                inner.host.frames_mut().flush();
            }
        });
    }

    /// True only when the raster window already contains the exact requested ticket and view.
    /// A repeated playback demand still needs its own acknowledgement and presentation.
    pub fn cpu_can_retain(&self) -> bool {
        self.with(|inner| {
            if inner.closed || inner.dirty || inner.painter.is_some() || inner.status != PaintStatus::Ready {
                return false;
            }
            let Some(shown) = &inner.cpu_shown else { return false };
            if inner.transport.is_some_and(|d| inner.submitted != Some(d)) { return false; }
            inner.host.presentation.as_ref() == Some(&shown.key.view)
                && inner.host.frames().stage_ticket().is_some_and(|ticket| ticket.key() == &shown.key.prepared)
        }).unwrap_or(false)
    }

    /// A successful window post, not a test readback, acknowledges a CPU frame. Otherwise the playback
    /// transport waits forever for a GPU submission on a device which has no GPU painter.
    pub fn cpu_submitted(&self, kept: &super::CpuPictures) {
        let Some(shown) = &kept.rendered else { return };
        self.with(|inner| {
            if inner.closed || inner.painter.is_some() { return; }
            let changed = inner.cpu_shown.as_ref().is_none_or(|old| old.key != shown.key);
            inner.cpu_shown = Some(shown.clone());
            inner.status = PaintStatus::Ready;
            if let Some(demand) = inner.transport && shown.key.prepared.tick == demand.tick {
                inner.submitted = Some(demand);
                inner.progress.notify();
            } else if changed {
                inner.progress.notify();
            }
        });
    }

    /// The render path, second half: records the last complete picture into the widget's pass (the widget set its
    /// viewport and scissor). Nothing is drawn, and `false` is returned, until a first picture is complete.
    pub fn present(&self, pass: &mut wgpu::RenderPass<'_>) -> bool {
        self.with(|inner| inner.present(pass)).unwrap_or(false)
    }

    /// The coalesced wake: its answers become [`Event::Progress`] (the subscription in `styk_ui::stage`).
    pub fn progress(&self) -> Arc<Progress> {
        self.progress.clone()
    }

    /// The platform's input queue for this stage: pen samples reach the host when [`Event::Progress`] drains it, and the
    /// queue wakes the stage when it stops being empty.
    pub fn set_input(&self, queue: InputQueue) {
        queue.set_waker(self.progress.wake());
        self.with(|inner| inner.input = Some(queue));
    }

    /// Whether the view is easing or a gesture's idle window is open: the widget sends [`Event::Tick`] on each redraw.
    pub fn moving(&self) -> bool {
        self.with(|inner| inner.host.interacting()).unwrap_or(false)
    }

    /// The hand over the stage: open while Space is held or the Pan tool is the tool, closed while a pan drag is
    /// captured (today's `panning` and `dragging` classes).
    pub fn cursor(&self) -> Cursor {
        self.with(|inner| inner.cursor()).unwrap_or(Cursor::Default)
    }

    /// The artboard's rectangle in the stage's logical pixels (left, top, width, height) for the backing drawn beneath
    /// the picture (`placeArtboard`): where the canvas lies in the picture on show, so the two never disagree while a
    /// newer picture is on its way; the current view before a first picture.
    pub fn artboard(&self) -> Option<[f64; 4]> {
        self.with(|inner| {
            let canvas = inner.host.canvas().map(f64::from);
            match inner.painter.as_ref().and_then(Painter::shown_key) {
                Some(key) => {
                    let shown = &key.view;
                    [shown.pan[0] / shown.density, shown.pan[1] / shown.density, canvas[0] * shown.zoom / shown.density, canvas[1] * shown.zoom / shown.density]
                }
                None => {
                    let view = inner.host.view();
                    [view.pan[0], view.pan[1], canvas[0] * view.zoom, canvas[1] * view.zoom]
                }
            }
        })
    }

    pub fn view(&self) -> Option<super::View> {
        self.with(|inner| inner.host.view())
    }

    /// A window point (logical pixels) in document coordinates, as the stage's pointer input maps it; `None` while the
    /// stage is busy.
    pub fn window_to_document(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        self.with(|inner| {
            let (view, viewport, canvas) = (inner.host.view(), inner.host.viewport(), inner.host.canvas());
            view.stage_to_document(viewport.window_to_stage(point), canvas, None)
        })
    }

    /// A stage point (the pointer's logical stage coordinates) in document coordinates; `None` while the stage is busy.
    pub fn stage_to_document(&self, point: [f64; 2]) -> Option<[f64; 2]> {
        self.with(|inner| inner.host.view().stage_to_document(point, inner.host.canvas(), None))
    }

    pub fn viewport(&self) -> Option<Viewport> {
        self.with(|inner| inner.host.viewport())
    }

    /// Why the paint worker could not start, if it could not: a new graphics context is the only retry.
    pub fn fault(&self) -> Option<PaintError> {
        self.with(|inner| inner.fault.clone()).flatten()
    }

    /// The painter's last report: `Pending` until a picture is complete, `Failed` when the newest request was refused
    /// (the previous picture stays), `Closed` after [`Surface::close`].
    pub fn status(&self) -> PaintStatus {
        self.with(|inner| inner.status.clone()).unwrap_or(PaintStatus::Closed)
    }

    /// A compositor may retain a submitted buffer on UI-only changes. Its ticket changes on
    /// every painted picture (including a view change or a preview within the same revision).
    /// A repeated playback demand still needs an actual post, even at the same tick.
    pub fn gpu_picture_stamp(&self) -> Option<((u64, u64, u64, u64), bool)> {
        self.with(|inner| {
            let painter = inner.painter.as_ref()?;
            let stamp = painter.shown_stamp()?;
            let repeat = inner.transport.is_some_and(|demand| inner.submitted != Some(demand)
                && painter.shown_key().is_some_and(|key| key.prepared.tick == demand.tick));
            Some((stamp, repeat))
        }).flatten()
    }

    /// The frame of the animation the picture on show was painted for, once there is a picture.
    pub fn shown_tick(&self) -> Option<f64> {
        self.with(|inner| inner.shown_key().map(|key| key.prepared.tick)).flatten()
    }

    /// The document revision the picture on show was painted from (Draw's wet ink leaves once it holds the stroke).
    pub fn shown_revision(&self) -> Option<u64> {
        self.with(|inner| inner.shown_key().map(|key| key.prepared.revision)).flatten()
    }

    /// The document revision the stage asks frames of, and the one the picture on show was made from (the probe's check
    /// that an edit reaches the picture).
    pub fn revisions(&self) -> Option<(u64, Option<u64>)> {
        self.with(|inner| (inner.host.frames().revision(), inner.shown_key().map(|key| key.prepared.revision)))
    }

    /// How long the picture on show took to build and to paint, in milliseconds (the probe's breakdown).
    pub fn timings(&self) -> Option<[f64; 7]> {
        self.with(|inner| inner.painter.as_ref().and_then(Painter::timings)).flatten()
    }

    /// Whether the picture on show answers the newest demand.
    pub fn ready(&self) -> bool {
        self.status() == PaintStatus::Ready
    }

    /// Closes the painter and the host. Neither joins a worker (`docs/native/stage.md`).
    pub fn close(&self) {
        self.with(Inner::close);
    }

    /// The graphics context goes away, or memory runs short: the painter and the pictures it holds on the device are let
    /// go now (its worker reclaims them; nothing is joined), and nothing touches the device again. The next
    /// [`Surface::prepare`] makes a painter on the context it is given, whatever its identity, and paints the frame again.
    pub fn release_painter(&self) {
        self.with(|inner| {
            if let Some(mut painter) = inner.painter.take() {
                painter.close();
            }
            inner.gpu = None;
            inner.cpu_shown = None;
            inner.fault = None;
            inner.status = PaintStatus::Pending;
            inner.dirty = true;
        });
        self.progress.notify();
    }

    /// Memory runs short: every frame the scheduler keeps (built ahead, for playback, onion skins, previews, the one on
    /// show) is let go on its workers, and the frame on show is asked for again when the stage next prepares.
    pub fn trim_frames(&self) {
        self.with(|inner| {
            if !inner.closed {
                let _ = inner.host.frames_mut().republish();
                inner.dirty = true;
            }
        });
        self.progress.notify();
    }

    /// The frame scheduler's numbers (what it keeps), for the tests of the memory it lets go.
    #[cfg(feature = "testing")]
    pub fn frame_stats(&self) -> Option<frames::Stats> {
        self.with(|inner| inner.host.frames().stats()).flatten()
    }

    #[cfg(feature = "testing")]
    pub fn take_calls(&self) -> Vec<Call> {
        self.with(|inner| std::mem::take(&mut inner.calls)).unwrap_or_default()
    }

    #[cfg(feature = "testing")]
    pub fn painter_exited(&self) -> bool {
        self.with(|inner| inner.painter.as_ref().is_none_or(Painter::worker_exited)).unwrap_or(false)
    }

    #[cfg(feature = "testing")]
    pub fn shown_key(&self) -> Option<super::PaintKey> {
        self.with(|inner| inner.shown_key().cloned()).flatten()
    }

    /// Screenshot and test seam: the shown picture's texture (never mapped on the interface thread).
    #[cfg(feature = "testing")]
    pub fn with_texture<R>(&self, read: impl FnOnce(&wgpu::Texture) -> R) -> Option<R> {
        self.with(|inner| inner.painter.as_ref().and_then(|p| p.texture().map(read))).flatten()
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.close();
    }
}

/// Where the widget is: logical window pixels and the window's density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub origin: [f64; 2],
    pub size: [f64; 2],
    pub dpr: f64,
}

/// The toolkit's graphics context, the same device, queue and target format it draws with.
#[derive(Clone, Copy)]
pub struct Gpu<'a> {
    pub id: GpuId,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub format: wgpu::TextureFormat,
}

impl Inner {
    fn shown_key(&self) -> Option<&super::PaintKey> {
        self.painter.as_ref().and_then(Painter::shown_key).or_else(|| self.cpu_shown.as_ref().map(|shown| &shown.key))
    }

    fn marks_in(&self, uid: Option<u32>) -> Vec<super::Mark> {
        if let Some(painter) = &self.painter {
            return painter.marks_in(uid).unwrap_or_default();
        }
        let Some(shown) = &self.cpu_shown else { return Vec::new() };
        let Some(handles) = &shown.handles else { return Vec::new() };
        Painter::project_marks(&shown.key, shown.matrix, handles, uid)
    }

    /// Asks for the handles the switches and the selection call for. True when that changed the demand.
    fn handle_request(&mut self) -> bool {
        // A dense frame keeps the rule until it holds fewer than three quarters of the budget: the picture on show says
        // whether the frame before was dense.
        if let Some(dense) = self.painter.as_ref().and_then(Painter::shown_dense) { self.dense.0 = dense; }
        // No handles while playing, as today.
        let request = (self.switches.joints && !self.playing).then(|| crate::engine::HandleRequest {
            selected_uid: self.selection.0,
            selected_uids: self.selection.1.clone(),
            selected_joint: self.selection.2,
            show_unselected: self.build.is_none() && self.look.show_unselected,
            builder: self.build.is_some(),
            show_static: self.build == Some(true),
            // A new figure not drawn yet shows no handles at all.
            only_uid: self.build.map(|_| self.selection.0.unwrap_or(u32::MAX)),
            locked_layers: self.selection.3.clone(),
            focus_layers: self.selection.4.clone(),
            auto_size: self.look.auto_size,
            min_diameter: MIN_DIAMETER,
            max_diameter: self.look.size.saturating_mul(2),
            dense: Some(crate::engine::DenseRule { budget: DENSE_BUDGET, was: self.dense.0 }),
        });
        if self.scene.handles == request {
            return false;
        }
        self.scene.handles = request;
        self.dirty = true;
        true
    }

    fn now_ms(&self) -> f64 {
        self.clock.now().as_secs_f64() * 1000.0
    }

    fn event(&mut self, event: Event) -> Result<Outcome, Error> {
        if self.closed {
            return Err(Error::Unavailable);
        }
        let mut outcome = Outcome::default();
        let now = self.now_ms();
        let before = self.host.view();
        let result = match event {
            Event::Pointer(pointer) => match self.host.pointer(pointer, self.navigation) {
                Ok(routed @ (InputResult::Route(_) | InputResult::Cancel(_))) => {
                    outcome.routed.push(routed);
                    Ok(())
                }
                Ok(_) => Ok(()),
                Err(error) => Err(error),
            },
            Event::Wheel(wheel) => {
                let [dx, dy] = wheel.delta.browser();
                let zooms = self.gestures.scroll_zooms || wheel.modifiers.contains(Modifiers::CTRL) || wheel.modifiers.contains(Modifiers::META);
                if zooms {
                    self.host.wheel(dy, wheel.point, now, self.gestures.smooth, self.gestures.reduced_motion)
                } else {
                    self.host.wheel_pan([dx, dy], wheel.modifiers.contains(Modifiers::SHIFT), now)
                }
            }
            Event::Space(held) => {
                self.navigation.space = held;
                Ok(())
            }
            Event::PanTool(on) => {
                self.navigation.pan_tool = on;
                Ok(())
            }
            Event::Pen(events) => self.pen(events, &mut outcome),
            Event::Pan(delta) => self.host.pan_by(delta),
            Event::Zoom { factor, at } => self.host.zoom_by(factor, Some(at)),
            Event::FitCanvas => self.host.fit_canvas(),
            Event::FitSelection(Some(bounds)) => self.host.fit_selection(bounds, None),
            Event::FitSelection(None) => self.host.fit_canvas(),
            Event::Tick => self.host.advance(now).map(drop),
            Event::Progress => {
                self.host.frames_mut().flush();
                // A picture that landed dense, or no longer dense, changes the frames' rule (the next frame's request).
                if self.painter.as_ref().and_then(Painter::shown_dense).is_some_and(|dense| dense != self.dense.0) && self.handle_request() { self.request(); }
                let mut events = Vec::new();
                if let Some(queue) = &self.input {
                    queue.drain(&mut events);
                }
                self.pen(events, &mut outcome)
            }
            Event::Blur => {
                self.navigation.space = false;
                self.host.cancel_gestures();
                Ok(())
            }
            // The core opens it; nothing of the view changes.
            Event::ContextMenu { .. } | Event::AddMenu { .. } | Event::TweenMenu { .. } | Event::DoubleClick { .. } => Ok(()),
            // The core's touch state takes these before the stage (`stage::touch`).
            Event::Modifier { .. } | Event::Device(_) => Ok(()),
            Event::Tool(tool) => {
                self.navigation.pan_tool = tool == super::Tool::Hand;
                outcome.changed = true;
                Ok(())
            }
            Event::Switch(switch, on) => {
                if self.switches.get(switch) != on {
                    self.switches.set(switch, on);
                    self.scene.effects = self.switches.effects;
                    self.handle_request();
                    self.dirty = true;
                    outcome.changed = true;
                }
                Ok(())
            }
            Event::Frame(tick) => {
                if !tick.is_finite() || tick < 0.0 {
                    return Err(Error::Invalid);
                }
                self.tick = tick;
                self.dirty = true;
                outcome.changed = true;
                Ok(())
            }
        };
        result.map_err(|_| Error::Invalid)?;
        if self.host.view() != before {
            self.dirty = true;
            outcome.changed = true;
        }
        if self.dirty {
            self.request();
        }
        Ok(outcome)
    }

    fn pen(&mut self, events: Vec<InputEvent>, outcome: &mut Outcome) -> Result<(), frames::Error> {
        let mut result = Ok(());
        for event in events {
            match self.host.pen_navigation(event, self.navigation) {
                Ok(routed @ (InputResult::Route(_) | InputResult::Cancel(_))) => outcome.routed.push(routed),
                Ok(_) => {}
                Err(error) => result = Err(error),
            }
        }
        result
    }

    /// Demands the frame for the view and tick as they are now: the host's scheduler key, then the painter's ticket.
    /// Metadata only; the painter's worker does the work.
    fn request(&mut self) {
        if self.closed {
            return;
        }
        #[cfg(feature = "testing")]
        self.calls.push(Call::Request);
        self.handle_request();
        // Every demand goes out at once: the frame scheduler finishes a frame it is building even when a newer one
        // is asked for, and the paint worker paints the newest finished frame while the next is being built.
        let Some(key) = self.fault.is_none().then(|| self.host.request(self.tick, self.quality, self.samples, self.scene.clone()).ok()).flatten() else {
            return;
        };
        // Outside playback the frames around this one are built ahead, so a step, a seek or a scrub nearby shows on
        // the next turn. Playback has its own lookahead.
        if !self.playing && self.scene.shown.is_none() && self.scene.translations.is_empty() {
            let mut playback = self.scene.clone();
            playback.camera = true;
            playback.clip_to_canvas = true;
            playback.handles = None;
            playback.onions.clear();
            let _ = self.host.frames_mut().around(self.tick, key.prepared.inputs.clone(), Some(Arc::new(frames::Inputs { scene: playback })));
        }
        match self.painter.as_mut() {
            Some(painter) => {
                if painter.request(&self.host).is_ok() {
                    self.dirty = false;
                    // A newer demand than the picture on show: pending until the painter reports its own.
                    self.status = PaintStatus::Pending;
                    if self.asked.is_none() { self.asked = Some(self.now_ms()); }
                }
            }
            // Without a painter the demand waits for the one `prepare` creates.
            None => self.dirty = true,
        }
    }

    /// The widget's place as the host's viewport: false while it has no size.
    fn place(&mut self, place: Place) -> bool {
        let viewport = Viewport { origin: place.origin, size: place.size, dpr: place.dpr, ..self.host.viewport() };
        if viewport.valid() && viewport != self.host.viewport() && self.host.resize(viewport).is_ok() {
            self.dirty = true;
        }
        viewport.valid()
    }

    fn prepare(&mut self, place: Place, gpu: Gpu<'_>) {
        if self.closed {
            return;
        }
        // The widget calls prepare after the preceding encoder was submitted, never at mere picture readiness.
        if let Some(demand) = self.encoded.take() {
            if self.transport == Some(demand) { self.submitted = Some(demand); self.progress.notify(); }
        }
        #[cfg(feature = "testing")]
        self.calls.push(Call::Observe);
        if !self.place(place) {
            return;
        }
        if self.gpu != Some(gpu.id) {
            #[cfg(feature = "testing")]
            self.calls.push(Call::Attach);
            // A new context needs a new painter; the old one's pictures belong to the old device. This is the one
            // place a painter is made, so a worker that cannot start is tried once per context, never every frame.
            if let Some(mut old) = self.painter.take() {
                old.close();
            }
            self.cpu_shown = None;
            self.gpu = Some(gpu.id);
            self.fault = None;
            match Painter::new(gpu.device, gpu.queue, gpu.format, self.spawner.as_ref(), self.clock.clone(), self.progress.wake(), self.limits) {
                Ok(painter) => {
                    self.painter = Some(painter);
                    self.status = PaintStatus::Pending;
                }
                Err(error) => {
                    let fault = PaintError::Device(format!("the paint worker did not start: {}", error.0));
                    self.status = PaintStatus::Failed(fault.clone());
                    self.fault = Some(fault);
                }
            }
            self.dirty = true;
        }
        if self.dirty {
            self.request();
        }
        #[cfg(feature = "testing")]
        self.calls.push(Call::Flush);
        self.host.frames_mut().flush();
        if let Some(painter) = self.painter.as_mut() {
            #[cfg(feature = "testing")]
            self.calls.push(Call::Update);
            self.status = painter.update();
            if self.status != PaintStatus::Pending { self.asked = None; }
        }
    }

    fn present(&mut self, pass: &mut wgpu::RenderPass<'_>) -> bool {
        #[cfg(feature = "testing")]
        self.calls.push(Call::Present);
        let shown = self.painter.as_ref().is_some_and(|painter| painter.present(pass));
        if shown {
            if let Some(demand) = self.transport {
                if self.painter.as_ref().and_then(|p| p.shown_key()).is_some_and(|key| key.prepared.tick == demand.tick) {
                    self.encoded = Some(demand);
                    // Schedule the post-submission observation even when the view itself is at rest.
                    self.progress.notify();
                }
            }
        }
        shown
    }

    fn cursor(&self) -> Cursor {
        if self.host.pan_gesture.is_some() {
            Cursor::Grabbing
        } else if self.navigation.space || self.navigation.pan_tool {
            Cursor::Grab
        } else {
            Cursor::Default
        }
    }

    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if let Some(painter) = self.painter.as_mut() {
            painter.close();
        }
        self.host.close();
        self.status = PaintStatus::Closed;
    }
}

impl Event {
    /// The stage event an automation step (`styk_core::automation`) is: the steps the stage takes, in the same
    /// logical stage pixels, run through the same dispatch as the widget's own events. Other steps are the runner's.
    pub fn from_step(step: &crate::automation::Step) -> Option<Event> {
        use crate::automation::Step;
        match step {
            Step::Pan(delta) => Some(Event::Pan(*delta)),
            Step::Zoom { factor, at } => Some(Event::Zoom { factor: *factor, at: *at }),
            Step::Pointer(pointer) => Some(Event::Pointer(*pointer)),
            Step::Frame(tick) => Some(Event::Frame(*tick)),
            _ => None,
        }
    }
}
