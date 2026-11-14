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

use styk_core::stage::{CpuPictures, Place, Surface};
use styk_host::Host;
use styk_render::wgpu;

use super::facts::{Encoders, Published, Sources};
use super::incoming::{self, stage::Sample, Turn};
use super::state::{State, TestHooks};
use crate::failure::Failure;
use crate::stage::{Gpu, Painter, Wake};

/// What the stage shows around the canvas: the pasteboard of the app's dark theme.
const PASTEBOARD: wgpu::Color = wgpu::Color { r: 0.11, g: 0.11, b: 0.12, a: 1.0 };
/// The same, as the CPU writes it.
const PASTEBOARD_RGB: [u8; 3] = [28, 28, 31];

/// Told the serial of each snapshot published, on the core's thread.
pub type Notify = Arc<dyn Fn(u64) + Send + Sync>;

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
        host.core.set_pen_queue(self.state.input.clone());
        self.host = Some(host);
        self.kicked.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Runs a batch of messages Kotlin wrote. One that cannot be read or run is said to the person, never a panic.
    pub fn receive(&mut self, batch: &[u8]) {
        let Some(host) = self.host.as_mut() else { return };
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
        let (picture, at) = surface.cpu_picture(&mut self.cpu)?;
        let (width, height) = (size[0] as usize, size[1] as usize);
        let mut out = [PASTEBOARD_RGB[0], PASTEBOARD_RGB[1], PASTEBOARD_RGB[2], 255].repeat(width * height);
        for y in 0..height.min(at[1] as usize) {
            for x in 0..width.min(at[0] as usize) {
                let from = (y * at[0] as usize + x) * 4;
                let to = (y * width + x) * 4;
                let alpha = u32::from(picture[from + 3]);
                for channel in 0..3 {
                    let over = (u32::from(picture[from + channel]) * alpha + u32::from(PASTEBOARD_RGB[channel]) * (255 - alpha) + 127) / 255;
                    out[to + channel] = over as u8;
                }
            }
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
        if let Some(host) = self.host.as_mut() {
            if attached {
                host.surface_ready();
            } else {
                host.surface_lost();
            }
        }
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
        if stage_progress || self.sampled.swap(false, Ordering::SeqCst) {
            host.send(styk_core::commands::Command::Stage(styk_core::stage::Event::Progress));
            // An answered poll leaves no waker: the next turn polls again and leaves one.
            if let Some(wake) = &self.wake {
                wake();
            }
        }
        host.frame();
        self.state.dialogs.extend(host.take_dialogs());
        let host = self.host.as_ref().expect("started");
        if let Some(serial) = self.encoders.publish(&Sources { host, state: &self.state })
            && let Some(notify) = &self.notify
        {
            notify(serial);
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
        for surface in self.surfaces.drain(..).filter_map(|surface| surface.upgrade()) {
            surface.release_painter();
        }
    }

    fn prepare(&mut self, gpu: Option<&Gpu>, size: [u32; 2]) -> Result<bool, Failure> {
        let Some(surface) = self.host.as_ref().and_then(Host::stage) else { return Ok(true) };
        let dpr = self.state.dpr;
        let place = Place { origin: [0.0, 0.0], size: [f64::from(size[0]) / dpr, f64::from(size[1]) / dpr], dpr };
        match gpu {
            Some(gpu) => {
                self.remember(&surface);
                surface.prepare(place, styk_core::stage::Gpu { id: self.gpu, device: gpu.device, queue: gpu.queue, format: gpu.format });
            }
            // The CPU backend: the stage has its size, its view and its frames; `paint_cpu` draws the frame.
            None => surface.prepare_cpu(place),
        }
        Ok(true)
    }

    fn paint_gpu(&mut self, _gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2]) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("styk android core stage"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(PASTEBOARD), store: wgpu::StoreOp::Store },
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
        self.cpu_frame(size).unwrap_or_else(|| [PASTEBOARD_RGB[0], PASTEBOARD_RGB[1], PASTEBOARD_RGB[2], 255].repeat(size[0] as usize * size[1] as usize))
    }
}
