//! The application core on its thread (docs/ANDROID.md, "The core's thread"): a [`stage::Painter`](crate::stage::Painter)
//! that owns the [`Host`], so the core, the device and the surface live on one thread, as the core's own stage contract
//! has it (`styk_core::stage::Surface` is shared by the core and the render path on one thread: its lock is only tried).
//!
//! Kotlin's main thread never runs any of it: it posts messages and samples to this thread and reads the published facts.
//! The thread turns the core whenever something woke it (a worker's progress, a message, a sample), publishes what
//! changed, tells Kotlin, and draws the stage through `Surface::prepare` and `Surface::present` on the device it owns.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::task::Waker;
use std::time::Duration;

use styk_core::stage::{CpuPictures, Place, Surface};
use styk_host::Host;
use styk_render::wgpu;

use super::facts::{Encoders, Published, Sources};
use super::incoming::{self, stage::Sample, Turn};
use super::state::{State, TestHooks};
use crate::failure::Failure;
use crate::stage::{Gpu, Painter, Wake};

/// Told the serial and playback bit only; the render thread never decodes an entire UI snapshot for audio focus.
pub type Notify = Arc<dyn Fn(u64, bool) + Send + Sync>;

/// Wakes the core's thread from a worker (the core's `Progress` asks for a `std::task::Waker`).
struct ThreadWaker(Wake);

impl std::task::Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        (self.0)()
    }
}

pub struct CorePainter {
    host: Option<Host>,
    state: State,
    encoders: Encoders,
    notify: Option<Notify>,
    /// Set by every wake: the next turn draws.
    kicked: Arc<AtomicBool>,
    /// Set when the pen queue received samples: the next turn hands the stage its progress, which feeds Draw.
    sampled: Arc<AtomicBool>,
    wake: Option<Wake>,
    waker: Option<Waker>,
    /// The current graphics context's id: a new device is a new id (`styk_core::stage::Gpu::id`).
    gpu: u64,
    /// Every stage surface drawn on this device, told when the device goes (`Surface::release_painter`).
    surfaces: Vec<Weak<Surface>>,
    /// The pictures the CPU picture of the stage keeps.
    cpu: CpuPictures,
    cpu_ready: Option<Vec<u8>>,
    posted: Option<Picture>,
    pending: Option<Picture>,
    retained: bool,
}

struct Picture {
    owner: Weak<Surface>,
    stamp: Option<(u64, u64, u64, u64)>,
    size: [u32; 2],
    paste: [u8; 3],
}

impl Picture {
    fn same(&self, other: &Self) -> bool {
        self.owner.ptr_eq(&other.owner) && self.stamp == other.stamp && self.size == other.size && self.paste == other.paste
    }
}

impl CorePainter {
    pub fn new(published: Arc<Published>, test: Option<TestHooks>, notify: Option<Notify>) -> CorePainter {
        CorePainter {
            host: None,
            state: State::new(test),
            encoders: Encoders::new(published),
            notify,
            kicked: Arc::new(AtomicBool::new(true)),
            sampled: Arc::new(AtomicBool::new(false)),
            wake: None,
            waker: None,
            gpu: 0,
            surfaces: Vec::new(),
            cpu: CpuPictures::default(),
            cpu_ready: None,
            posted: None,
            pending: None,
            retained: false,
        }
    }

    /// Starts the core on this thread with the services `options` hands it.
    pub fn start(&mut self, options: styk_host::Options) -> Result<(), Failure> {
        let mut host = Host::start(options).map_err(Failure::Error)?;
        // The platform's samples reach Draw's strokes from this queue, and each wakes this thread (the host never attached
        // one before: the audit's DR gap 2).
        if let Some(wake) = &self.wake {
            let (wake, sampled) = (wake.clone(), self.sampled.clone());
            self.state.input.set_waker(Arc::new(move || {
                sampled.store(true, Ordering::SeqCst);
                wake();
            }));
        }
        // Android may deliver ACTION_CANCEL after a palm has already reached the editor.
        host.core.defer_first_drawing_layer();
        host.core.set_pen_queue(self.state.input.clone());
        self.host = Some(host);
        self.kicked.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Runs a batch of messages Kotlin wrote. One that cannot be read or run is said to the person, never a panic.
    pub fn receive(&mut self, batch: &[u8]) {
        let Some(host) = self.host.as_mut() else { return };
        // Motion and command batches are posted to this same stage queue in order. Drain only samples
        // already delivered before this batch, while their tool, layer, frame and transform still apply.
        // Otherwise Select → drag → Brush in one turn can accidentally paint the whole selection path.
        if self.sampled.swap(false, Ordering::SeqCst) {
            host.send(styk_core::commands::Command::Stage(styk_core::stage::Event::Progress));
        }
        let mut turn = Turn { host, state: &mut self.state };
        if let Err(error) = incoming::run(&mut turn, batch) {
            turn.host.notify_failure(format!("a message from the interface could not be run: {error}"));
        }
        self.kicked.store(true, Ordering::SeqCst);
    }

    /// A motion event's samples (`incoming::stage::motion`).
    pub fn motion(&mut self, samples: &[Sample]) {
        let Some(host) = self.host.as_mut() else { return };
        incoming::stage::motion(&mut Turn { host, state: &mut self.state }, samples);
        self.kicked.store(true, Ordering::SeqCst);
    }

    /// Bytes from Kotlin that could not be read: said to the person as a failure.
    pub fn refused(&mut self, error: String) {
        if let Some(host) = self.host.as_mut() {
            host.notify_failure(format!("a message from the interface could not be read: {error}"));
        }
    }

    /// The stage's frame drawn on the CPU over the pasteboard, `size` pixels from the top left (straight, opaque RGBA), or
    /// `None` until the frame scheduler has the frame the stage asked for: the CPU backend's picture, and a test's.
    pub fn cpu_frame(&mut self, size: [u32; 2]) -> Option<Vec<u8>> {
        let surface = self.host.as_ref().and_then(Host::stage)?;
        let (mut pixels, at) = surface.cpu_picture(&mut self.cpu)?;
        let paste = self.state.pasteboard;
        // Reuse the raster buffer. Most of a stage is either fully opaque artwork or
        // empty pasteboard; only partially covered edges need three blend operations.
        let solid = [paste[0], paste[1], paste[2], 255];
        for pixel in pixels.chunks_exact_mut(4) {
            match pixel[3] {
                255 => {}
                0 => pixel.copy_from_slice(&solid),
                alpha => {
                    let alpha = u32::from(alpha);
                    for (dst, bg) in pixel[..3].iter_mut().zip(paste) {
                        *dst = ((u32::from(*dst) * alpha + u32::from(bg) * (255 - alpha) + 127) / 255) as u8;
                    }
                    pixel[3] = 255;
                }
            }
        }
        if size == at { return Some(pixels); }
        let (width, height) = (size[0] as usize, size[1] as usize);
        let mut out = solid.repeat(width * height);
        let copy = width.min(at[0] as usize) * 4;
        for y in 0..height.min(at[1] as usize) {
            let from = y * at[0] as usize * 4;
            let to = y * width * 4;
            out[to..to + copy].copy_from_slice(&pixels[from..from + copy]);
        }
        Some(out)
    }

    /// The host, for what runs on this thread (the start's language, the tests).
    pub fn host(&mut self) -> Option<&mut Host> {
        self.host.as_mut()
    }

    fn remember(&mut self, surface: &Arc<Surface>) {
        if !self.surfaces.iter().any(|known| known.upgrade().is_some_and(|known| Arc::ptr_eq(&known, surface))) {
            self.surfaces.retain(|known| known.strong_count() > 0);
            self.surfaces.push(Arc::downgrade(surface));
        }
    }
}

impl Painter for CorePainter {
    fn started(&mut self, wake: Wake) {
        let kicked = self.kicked.clone();
        let inner = wake.clone();
        let wake: Wake = Arc::new(move || {
            kicked.store(true, Ordering::SeqCst);
            inner();
        });
        self.waker = Some(Waker::from(Arc::new(ThreadWaker(wake.clone()))));
        self.wake = Some(wake);
    }

    fn surface(&mut self, attached: bool) {
        self.invalidate_picture();
        if let Some(host) = self.host.as_mut() {
            if attached {
                host.surface_ready();
            } else {
                host.surface_lost();
            }
        }
    }

    fn wake_after(&self) -> Option<Duration> {
        // Test sessions use a manually advanced clock. Device sessions use the
        // host's monotonic clock for playback, recovery and pending settings.
        if self.state.test.is_some() { return None; }
        let host = self.host.as_ref()?;
        let due = host.core.wake_deadline(false)?;
        Some(Duration::from_millis(due.saturating_sub(host.now())))
    }

    fn turn(&mut self) -> bool {
        let kicked = self.kicked.swap(false, Ordering::SeqCst);
        let Some(host) = self.host.as_mut() else { return false };
        // The stage's coalesced wake (a frame built, a picture painted) and new pen samples are one stage progress event, as
        // a desktop front end's stage subscription sends it: Draw reads the pen queue there, and the stage takes its frames.
        let stage_progress = match (host.stage(), &self.waker) {
            (Some(stage), Some(waker)) => stage.progress().poll(waker),
            _ => false,
        };
        let sampled = self.sampled.swap(false, Ordering::SeqCst);
        if stage_progress || sampled {
            host.send(styk_core::commands::Command::Stage(styk_core::stage::Event::Progress));
            // An answered poll leaves no waker: the next turn polls again and leaves one.
            if let Some(wake) = &self.wake {
                wake();
            }
        }
        host.frame();
        if self.state.catalogue.is_some() {
            incoming::effects::advance(&mut Turn { host, state: &mut self.state });
        }
        self.state.camera.update(host);
        self.state.dialogs.extend(host.take_dialogs());
        let host = self.host.as_ref().expect("started");
        if let Some(serial) = self.encoders.publish(&Sources { host, state: &self.state })
            && let Some(notify) = &self.notify
        {
            notify(serial, host.core.timeline().playing());
        }
        // Re-armed after the turn: a wake that came during it is the next turn.
        if let Some(waker) = &self.waker
            && host.progress().poll(waker)
            && let Some(wake) = &self.wake
        {
            wake();
        }
        kicked
    }

    fn gpu_ready(&mut self, _gpu: &Gpu) {
        // A new device is a new graphics context: the core makes a new painter for it at the next prepare.
        self.gpu += 1;
    }

    fn gpu_gone(&mut self) {
        self.invalidate_picture();
        for surface in self.surfaces.drain(..).filter_map(|surface| surface.upgrade()) {
            surface.release_painter();
        }
    }

    fn prepare(&mut self, gpu: Option<&Gpu>, size: [u32; 2]) -> Result<bool, Failure> {
        self.cpu_ready = None;
        self.pending = None;
        self.retained = false;
        let Some(surface) = self.host.as_ref().and_then(Host::stage) else { return Ok(true) };
        let dpr = self.state.dpr;
        let place = Place { origin: [0.0, 0.0], size: [f64::from(size[0]) / dpr, f64::from(size[1]) / dpr], dpr };
        match gpu {
            Some(gpu) => {
                self.remember(&surface);
                surface.prepare(place, styk_core::stage::Gpu { id: self.gpu, device: gpu.device, queue: gpu.queue, format: gpu.format });
                use styk_core::stage::PaintStatus;
                let status = surface.status();
                if let PaintStatus::Failed(error) = &status {
                    return Err(Failure::Error(format!("could not paint the stage: {error:?}")));
                }
                if status == PaintStatus::Closed { return Err(Failure::error("the stage is closed")); }
                let Some((stamp, repeat)) = surface.gpu_picture_stamp() else {
                    // A plain pasteboard must never replace a complete picture before the first delivery.
                    return Ok(false);
                };
                let picture = Picture { owner: Arc::downgrade(&surface), stamp: Some(stamp), size, paste: self.state.pasteboard };
                if !repeat && self.posted.as_ref().is_some_and(|shown| shown.same(&picture)) {
                    // Unrelated facts (windowed timeline, menus, etc.) must not wait on a swap.
                    // While a newer frame is pending, keep polling without replaying the old one.
                    if status == PaintStatus::Pending { return Ok(false); }
                    self.retained = true;
                } else {
                    // A completed intermediate picture is usable during a continuous scrub.
                    self.pending = Some(picture);
                }
            }
            // Keep the last complete frame on screen while the CPU waits for the next one.
            None => {
                surface.prepare_cpu(place);
                let picture = Picture { owner: Arc::downgrade(&surface), stamp: None, size, paste: self.state.pasteboard };
                if self.posted.as_ref().is_some_and(|shown| shown.same(&picture)) && surface.cpu_can_retain() {
                    self.retained = true;
                    return Ok(true);
                }
                self.cpu_ready = self.cpu_frame(size);
                self.pending = Some(picture);
                return Ok(self.cpu_ready.is_some());
            }
        }
        Ok(true)
    }

    fn picture_retained(&self) -> bool { self.retained }

    fn invalidate_picture(&mut self) {
        self.posted = None;
        self.pending = None;
        self.retained = false;
    }

    fn picture_timings(&self) -> Option<[f64; 7]> {
        self.host.as_ref()?.stage()?.timings()
    }

    fn paint_gpu(&mut self, _gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2]) {
        let [r, g, b] = self.state.pasteboard.map(|byte| f64::from(byte) / 255.0);
        let paste = wgpu::Color { r, g, b, a: 1.0 };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("styk android core stage"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(paste), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
        if let Some(surface) = self.host.as_ref().and_then(Host::stage) {
            surface.present(&mut pass);
        }
    }

    fn paint_cpu(&mut self, size: [u32; 2]) -> Vec<u8> {
        let [r, g, b] = self.state.pasteboard;
        self.cpu_ready.take().unwrap_or_else(|| [r, g, b, 255].repeat(size[0] as usize * size[1] as usize))
    }

    fn submitted(&mut self, cpu: bool) {
        if let Some(surface) = self.host.as_ref().and_then(Host::stage) {
            self.posted = self.pending.take();
            if cpu {
                surface.cpu_submitted(&self.cpu);
            } else {
                surface.submitted();
                // The next turn publishes the presented handles and tick. It retains this buffer.
                if let Some(wake) = &self.wake { wake(); }
            }
        } else {
            self.posted = None;
        }
    }
}
