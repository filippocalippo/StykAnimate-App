//! The application core on its thread (docs/ANDROID.md, "The core's thread"): a [`stage::Painter`](crate::stage::Painter)
//! that owns the [`Host`], so the core, the device and the surface live on one thread, as the core's own stage contract
//! has it (`styk_core::stage::Surface` is shared by the core and the render path on one thread: its lock is only tried).
//!
//! Kotlin's main thread never runs any of it: it posts messages and samples to this thread and reads the published facts.
//! The thread turns the core whenever something woke it (a worker's progress, a message, a sample), publishes what
//! changed, and draws the stage through `Surface::prepare` and `Surface::present` on the device it owns.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::task::Waker;
use std::time::Duration;

use styk_core::commands::{Command, CommandId, DialogRequest};
use styk_core::stage::{Place, Surface};
use styk_host::Host;
use styk_render::wgpu;
use styk_services::input::{InputEvent, InputQueue, InterruptReason, PenButtons, PenSample, Phase, Tool};

use super::facts::{Encoders, Extra, Published, Window};
use super::incoming::{Incoming, Sample};
use crate::failure::Failure;
use crate::stage::{Gpu, Painter, Wake};

/// What the stage shows around the canvas: the pasteboard of the app's dark theme.
const PASTEBOARD: wgpu::Color = wgpu::Color { r: 0.11, g: 0.11, b: 0.12, a: 1.0 };

/// Wakes the core's thread from a worker (the core's `Progress` asks for a `std::task::Waker`).
struct ThreadWaker(Wake);

impl std::task::Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        (self.0)()
    }
}

pub struct CorePainter {
    host: Option<Host>,
    published: Arc<Published>,
    encoders: Encoders,
    /// Set by every wake: the next turn draws.
    kicked: Arc<AtomicBool>,
    wake: Option<Wake>,
    waker: Option<Waker>,
    input: InputQueue,
    window: Window,
    dialogs: Vec<(u64, DialogRequest)>,
    /// Physical pixels per logical pixel of the stage's surface.
    dpr: f64,
    /// The current graphics context's id: a new device is a new id (`styk_core::stage::Gpu::id`).
    gpu: u64,
    /// Every stage surface drawn on this device, told when the device goes (`Surface::release_painter`).
    surfaces: Vec<Weak<Surface>>,
    /// Pointers of the last motion event still down, for their stage events.
    down: Vec<u32>,
}

impl CorePainter {
    pub fn new(published: Arc<Published>, input: InputQueue) -> CorePainter {
        CorePainter {
            host: None,
            encoders: Encoders::new(published.clone()),
            published,
            kicked: Arc::new(AtomicBool::new(true)),
            wake: None,
            waker: None,
            input,
            window: Window::default(),
            dialogs: Vec::new(),
            dpr: 1.0,
            gpu: 0,
            surfaces: Vec::new(),
            down: Vec::new(),
        }
    }

    /// Starts the core on this thread with the services `options` hands it.
    pub fn start(&mut self, options: styk_host::Options) -> Result<(), Failure> {
        let mut host = Host::start(options).map_err(Failure::Error)?;
        // The platform's samples reach Draw's strokes from this queue, and each wakes this thread (the host never attached
        // one before: the audit's DR gap 2).
        if let Some(wake) = &self.wake {
            let wake = wake.clone();
            self.input.set_waker(Arc::new(move || wake()));
        }
        host.core.set_pen_queue(self.input.clone());
        self.host = Some(host);
        self.kicked.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Bytes from Kotlin that could not be read: said to the person as a failure, never a panic.
    pub fn refused(&mut self, error: String) {
        if let Some(host) = self.host.as_mut() {
            host.notify_failure(format!("a message from the interface could not be read: {error}"));
        }
    }

    /// Runs one message Kotlin sent.
    pub fn receive(&mut self, message: Incoming) {
        let Some(host) = self.host.as_mut() else { return };
        let now = host.now();
        match message {
            Incoming::Run(id) => match CommandId::from_id(&id) {
                Some(command) => host.send(Command::Run(command)),
                None => host.notify_failure(format!("there is no command {id}")),
            },
            Incoming::Seek(tick) => host.send(Command::Timeline(styk_core::timeline::Event::Action { id: CommandId::TimelineSeek, payload: styk_core::timeline::Payload::Number(tick), now })),
            Incoming::Play => host.send(Command::Timeline(styk_core::timeline::Event::Action { id: CommandId::Play, payload: styk_core::timeline::Payload::None, now })),
            Incoming::Pointer(pointer) => host.send(Command::Stage(styk_core::stage::Event::Pointer(pointer))),
            Incoming::Zoom { factor, at } => host.send(Command::Stage(styk_core::stage::Event::Zoom { factor, at })),
            Incoming::Pan(delta) => host.send(Command::Stage(styk_core::stage::Event::Pan(delta))),
            Incoming::OpenFile(path) => host.open(path),
            Incoming::NewDocument => match Host::startup_document() {
                Ok(document) => host.open_document(document, String::new()),
                Err(error) => host.notify_failure(error),
            },
            Incoming::Activate(document) => host.send(Command::Activate(styk_core::identity::DocumentId::preview(document))),
            Incoming::AnswerDialog { dialog, path } => {
                self.dialogs.retain(|(id, _)| *id != dialog);
                host.answer_dialog(dialog, Ok(path));
            }
            Incoming::DismissMessage(id) => host.send(Command::Overlay { event: styk_core::overlay::host::Event::MessageDismiss(id), now }),
            Incoming::TimelineWindow(window) => self.window = window,
            Incoming::Density(dpr) => self.dpr = dpr.clamp(0.25, 8.0),
            Incoming::Hold(millis) => std::thread::sleep(Duration::from_millis(u64::from(millis))),
            Incoming::Motion(samples) => self.motion(&samples),
        }
        self.kicked.store(true, Ordering::SeqCst);
    }

    /// A `MotionEvent`'s samples: every one into the core's pen queue (Draw's strokes read it, with pressure and tilt), and
    /// the newest of each pointer as the stage's pointer event (picking, dragging and panning read those).
    fn motion(&mut self, samples: &[Sample]) {
        for sample in samples {
            let tool = match sample.tool {
                1 => Tool::Pen,
                2 => Tool::Eraser,
                3 => Tool::Mouse,
                _ => Tool::Touch,
            };
            if sample.phase == 4 {
                // A contact the system cancelled (a palm it rejected): the gesture ends and leaves nothing.
                self.input.push(InputEvent::Interrupted { pointer: sample.pointer, time_ns: sample.time_ns, reason: InterruptReason::Canceled });
                continue;
            }
            let mut pen = PenSample::at(sample.time_ns, sample.pointer, tool, f64::from(sample.x), f64::from(sample.y));
            pen.phase = match sample.phase {
                1 => Phase::Down,
                2 => Phase::Move,
                3 => Phase::Up,
                _ => Phase::Hover,
            };
            pen.pressure = if pen.phase == Phase::Up || pen.phase == Phase::Hover { 0.0 } else { sample.pressure.clamp(0.0, 1.0) };
            // Android's tilt is an angle from upright and an orientation about the screen's normal; the core's two tilts
            // are the angles in x and y.
            let (tilt, orientation) = (sample.tilt.to_degrees(), sample.orientation);
            pen.tilt_x = tilt * orientation.sin();
            pen.tilt_y = -tilt * orientation.cos();
            let mut buttons = if pen.phase == Phase::Down || pen.phase == Phase::Move { PenButtons::TIP } else { PenButtons::NONE };
            if sample.buttons & 1 != 0 {
                buttons = buttons | PenButtons::BARREL;
            }
            pen.buttons = buttons;
            self.input.push(InputEvent::Sample(pen));
        }
        // The stage's pointer events: one per pointer per event, from its newest sample, in logical stage pixels.
        let mut newest: Vec<&Sample> = Vec::new();
        for sample in samples.iter().rev() {
            if !newest.iter().any(|seen| seen.pointer == sample.pointer) {
                newest.push(sample);
            }
        }
        newest.reverse();
        for sample in newest {
            use styk_core::stage::input::{Button, Pointer, PointerPhase};
            let phase = match sample.phase {
                1 => PointerPhase::Down,
                2 => PointerPhase::Move,
                3 => PointerPhase::Up,
                4 => PointerPhase::Cancel,
                _ => continue,
            };
            let down = self.down.contains(&sample.pointer);
            if phase != PointerPhase::Down && !down {
                continue;
            }
            match phase {
                PointerPhase::Down => self.down.push(sample.pointer),
                PointerPhase::Up | PointerPhase::Cancel => self.down.retain(|pointer| *pointer != sample.pointer),
                PointerPhase::Move => {}
            }
            let point = [f64::from(sample.x) / self.dpr, f64::from(sample.y) / self.dpr];
            let pointer = Pointer { id: sample.pointer, phase, point, button: Button::Left, modifiers: styk_services::input::Modifiers::NONE };
            if let Some(host) = self.host.as_mut() {
                host.send(Command::Stage(styk_core::stage::Event::Pointer(pointer)));
            }
        }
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

    fn turn(&mut self) -> bool {
        let kicked = self.kicked.swap(false, Ordering::SeqCst);
        let Some(host) = self.host.as_mut() else { return false };
        host.frame();
        self.dialogs.extend(host.take_dialogs());
        let extra = Extra { window: self.window, dialogs: &self.dialogs };
        let host = self.host.as_ref().expect("started");
        self.encoders.publish(host, &extra);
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
        let Some(gpu) = gpu else {
            return Err(Failure::error("the core's stage draws with a graphics device; there is none on this device"));
        };
        let Some(surface) = self.host.as_ref().and_then(Host::stage) else { return Ok(true) };
        self.remember(&surface);
        let place = Place { origin: [0.0, 0.0], size: [f64::from(size[0]) / self.dpr, f64::from(size[1]) / self.dpr], dpr: self.dpr };
        surface.prepare(place, styk_core::stage::Gpu { id: self.gpu, device: gpu.device, queue: gpu.queue, format: gpu.format });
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
        [28u8, 28, 31, 255].repeat(size[0] as usize * size[1] as usize)
    }
}
