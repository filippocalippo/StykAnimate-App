//! The stage on an Android surface: one render thread of its own (`styk-render`), never Android's main thread, owns the
//! graphics device, the surface made from the window and everything drawn on it (docs/ANDROID.md, "The stage").
//!
//! The host's calls only post a command to the thread and return, except [`Stage::detach`], which waits until the thread has
//! let go of the surface: Android requires that nothing draws on a surface once `surfaceDestroyed` returns. What is drawn is
//! a [`Painter`]'s business (the proof's is `painter::DocumentPainter`; the application core's replaces it); how a frame
//! reaches the window is the stage's:
//!
//! * **Backends**, tried in the order the host gives: Vulkan, then GLES (both through wgpu), then the CPU (the painter draws
//!   pixels, the stage copies them into the window's buffer). A backend that cannot be opened is not tried again by this
//!   stage. A device lost three times within ten seconds counts as one that cannot be opened.
//! * **The surface lifecycle.** Attach makes a surface on the window (on the device kept from before, when there is one);
//!   resize configures it again; detach drops the surface and lets go of the window, keeping the device and what the painter
//!   made on it, so that a rotation or a trip to the background does not make the device again; [`Stage::trim`] (the
//!   system asking for memory while no surface is attached) and closing the stage release the device too.
//! * **A lost device** is the desktop stage's rule (`docs/engine/rendering.md`, "A lost device"): it is reported, nothing
//!   more is drawn on it, and a new device is made, on which the painter makes everything again (the proof decodes its
//!   pictures again, as `Engine::redecode_images` does for the browser's new stage). Validation errors nobody captured are
//!   kept for the log instead of panicking, and running out of memory ends the device.
//! * **No frame on a dead surface, no texture never presented.** A frame is drawn only while a window is attached, and a
//!   surface texture is acquired only once the painter said the frame can be drawn: one acquired is always presented.
//! * **A panic** on the render thread stops the stage: it releases the device, the surface and the window, reports the
//!   failure ([`Status::failure`], the listener) and answers every later call with it.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use styk_render::wgpu;
use wgpu::rwh::{RawDisplayHandle, RawWindowHandle};

use crate::failure::{self, Failure};

/// How long the render thread waits before asking a painter that was not ready again.
const POLL: Duration = Duration::from_millis(4);
/// The surface is hidden. Visibility can return without a resize; poll gently, and still wake on every command.
const OCCLUDED_POLL: Duration = Duration::from_millis(250);
/// How often an idle stage that holds a device asks it whether it was lost, as the browser's stage does
/// (`docs/engine/rendering.md`, "A lost device"): a driver reports a loss when it is polled, not by itself.
const DEVICE_POLL: Duration = Duration::from_secs(1);
/// A device lost this many times within [`LOSS_WINDOW`] is not made again on that backend.
const LOSSES: usize = 3;
// The tests count the losses, not the seconds: on a busy computer making a GLES device again takes seconds, and three losses
// in a row could fall outside ten.
const LOSS_WINDOW: Duration = if cfg!(test) { Duration::from_secs(120) } else { Duration::from_secs(10) };

/// A way to draw frames, in the order a host lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backend {
    Vulkan,
    Gles,
    Cpu,
}

impl Backend {
    /// The number Kotlin's `StykStage.Backend` uses.
    pub fn code(self) -> i32 {
        match self {
            Backend::Vulkan => 1,
            Backend::Gles => 2,
            Backend::Cpu => 3,
        }
    }

    pub fn from_code(code: i32) -> Result<Backend, Failure> {
        match code {
            1 => Ok(Backend::Vulkan),
            2 => Ok(Backend::Gles),
            3 => Ok(Backend::Cpu),
            other => Err(Failure::Error(format!("there is no backend {other}"))),
        }
    }

    /// The order a stage tries when the host does not choose: Vulkan, GLES, the CPU.
    pub const AUTO: [Backend; 3] = [Backend::Vulkan, Backend::Gles, Backend::Cpu];

    pub(crate) fn wgpu_backends(self) -> wgpu::Backends {
        match self {
            Backend::Vulkan => wgpu::Backends::VULKAN,
            Backend::Gles => wgpu::Backends::GL,
            Backend::Cpu => wgpu::Backends::empty(),
        }
    }
}

/// A window a stage draws on (on Android, an `ANativeWindow` made from the host's `Surface`).
pub trait Window: Send + 'static {
    /// The handles wgpu makes a surface from. `None` for a window that has none (the desktop tests' windows): the GPU then
    /// draws into a texture and [`Window::post`] receives its pixels.
    fn handles(&self) -> Option<(RawWindowHandle, RawDisplayHandle)>;
    /// Shows `rgba` (premultiplied RGBA, `size[0] * 4` bytes a row): the CPU's frames.
    fn post(&mut self, rgba: &[u8], size: [u32; 2]) -> Result<(), String>;
}

/// The device a painter draws with.
pub struct Gpu<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// The format of the target the painter draws into.
    pub format: wgpu::TextureFormat,
    pub backend: Backend,
}

/// Wakes a stage's render thread from any thread: the painter's next [`Painter::turn`] runs soon. Wakes before that turn
/// are one.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// The tests that count the windows, surfaces and devices of the whole process take this, one at a time: the stage's
/// tests and the application core's, whose thread is a stage too.
#[cfg(test)]
pub(crate) fn test_serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a stage draws. It lives on the render thread and is called there only, so it need not be able to cross threads
/// (the application core's host cannot): [`Stage::start_with`] makes it there.
pub trait Painter: 'static {
    /// The render thread started: `wake` wakes it from any thread (a worker of the painter's own). Called once, first.
    fn started(&mut self, _wake: Wake) {}
    /// A surface was handed over (`true`) or taken back (`false`): the app's lifecycle hears of it (the core's
    /// `surface_ready` and `surface_lost`).
    fn surface(&mut self, _attached: bool) {}
    /// The next application-clock deadline, if any. This must not depend on
    /// a GPU health check or on an unsolicited wake from a worker.
    fn wake_after(&self) -> Option<Duration> { None }
    /// Run after this turn's commands and on scheduled wakes. True when a frame is needed.
    fn turn(&mut self) -> bool {
        false
    }
    /// The stage made a device (its first, or one after a lost device): what drawing needs is made on it from now on.
    fn gpu_ready(&mut self, gpu: &Gpu);
    /// The device the painter drew with is going (lost, trimmed, the stage closing): drop everything made on it.
    fn gpu_gone(&mut self);
    /// Whether a frame can be drawn now at `size` (uploading what it needs on `gpu`, which is `None` on the CPU).
    /// `Ok(false)` keeps the picture on show and is asked again shortly; an error is reported and kept until the next
    /// [`Stage::update`]. The stage acquires the surface texture only after `Ok(true)`.
    fn prepare(&mut self, gpu: Option<&Gpu>, size: [u32; 2]) -> Result<bool, Failure>;
    /// True only when the target already contains this prepared frame and no presentation
    /// acknowledgement is owed. No texture, encoder, queue submission or present is needed.
    fn picture_retained(&self) -> bool { false }
    /// The target buffers changed, even if the final size equals the last
    /// submitted size. Do not retain the old window's pixels on a new target.
    fn invalidate_picture(&mut self) {}
    /// The frame scheduler and GPU worker's own durations, read only on a test's explicit request.
    fn picture_timings(&self) -> Option<[f64; 7]> { None }
    /// Draws the prepared frame into `target` (the stage submits and presents it).
    fn paint_gpu(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2]);
    /// Draws the prepared frame on the CPU: premultiplied RGBA, `size[0] * 4` bytes a row.
    fn paint_cpu(&mut self, size: [u32; 2]) -> Vec<u8>;
    /// The window accepted the prepared frame. Never called on a missed or failed presentation.
    fn submitted(&mut self, _cpu: bool) {}
}

/// What a stage is doing, as the host reads it.
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// Frames presented since the stage started.
    pub presented: u64,
    /// The backend drawing, and the adapter's name.
    pub backend: Option<Backend>,
    pub adapter: String,
    pub attached: bool,
    pub size: [u32; 2],
    pub device_losses: u32,
    /// The render thread's time for the last frame presented: preparing, drawing, submitting and presenting.
    pub draw_ms: f64,
    pub picture_ms: Option<[f64; 7]>,
    /// The painter's last error (the document failed, say): the stage goes on.
    pub error: Option<Failure>,
    /// Why the stage stopped (a panic on the render thread, or nothing able to draw).
    pub failure: Option<Failure>,
    /// The render thread has ended.
    pub stopped: bool,
}

impl Status {
    /// The record Kotlin reads (`StageStatus.fromNative`).
    pub fn to_record(&self) -> [i64; 10] {
        [
            self.presented as i64,
            self.backend.map_or(0, Backend::code) as i64,
            i64::from(self.attached),
            self.size[0] as i64,
            self.size[1] as i64,
            self.device_losses as i64,
            (self.draw_ms * 1000.0).round() as i64,
            i64::from(self.error.is_some()),
            i64::from(self.failure.is_some()),
            i64::from(self.stopped),
        ]
    }
}

/// What a stage tells its listener, on the render thread.
#[derive(Clone, Debug)]
pub enum Event {
    /// A backend opened: its name and the adapter's.
    Opened(Backend, String),
    /// A backend could not be opened, and why: the next one is tried.
    Refused(Backend, String),
    /// The device was lost, and why: a new one is being made.
    DeviceLost(String),
    /// The stage stopped.
    Failed(Failure),
}

impl Event {
    /// The kind number and message Kotlin's listener receives.
    pub fn to_record(&self) -> (i32, String) {
        match self {
            Event::Opened(backend, adapter) => (1, format!("{backend:?} · {adapter}")),
            Event::Refused(backend, reason) => (2, format!("{backend:?}: {reason}")),
            Event::DeviceLost(reason) => (3, reason.clone()),
            Event::Failed(failure) => (if failure.is_panic() { 5 } else { 4 }, failure.message().to_string()),
        }
    }
}

pub type Listener = Arc<dyn Fn(&Event) + Send + Sync>;

/// Windows, surfaces and devices alive in the process, for the tests of what a stage releases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub windows: usize,
    pub surfaces: usize,
    pub devices: usize,
}

static WINDOWS: AtomicUsize = AtomicUsize::new(0);
static SURFACES: AtomicUsize = AtomicUsize::new(0);
static DEVICES: AtomicUsize = AtomicUsize::new(0);

pub fn live() -> Live {
    Live { windows: WINDOWS.load(Ordering::SeqCst), surfaces: SURFACES.load(Ordering::SeqCst), devices: DEVICES.load(Ordering::SeqCst) }
}

/// Counts one of something alive while it lives.
struct Counted(&'static AtomicUsize);

impl Counted {
    fn new(counter: &'static AtomicUsize) -> Counted {
        counter.fetch_add(1, Ordering::SeqCst);
        Counted(counter)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Shared {
    measuring: AtomicBool,
    status: Mutex<Status>,
    changed: Condvar,
    listener: Mutex<Option<Listener>>,
}

impl Shared {
    fn update(&self, change: impl FnOnce(&mut Status), event: Option<Event>) {
        change(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()));
        self.changed.notify_all();
        if let Some(event) = event {
            let listener = self.listener.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some(listener) = listener {
                listener(&event);
            }
        }
    }

    fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

enum Command<P> {
    Attach(Box<dyn Window>, [u32; 2]),
    Resize([u32; 2]),
    Detach(SyncSender<()>),
    Update(Box<dyn FnOnce(&mut P) + Send>),
    /// An absolute scrub target, replaceable only by the next adjacent target.
    Scrub(Box<dyn FnOnce(&mut P) + Send>),
    /// The painter's `Wake`: one more turn.
    Wake,
    LoseDevice,
    Trim,
    Fail(String),
    /// A test's: this backend fails to open from now on, as a driver that refuses would.
    Refuse(Backend),
    Stop,
}

/// A stage: the handle the host holds. Dropping it stops the render thread without waiting for it.
pub struct Stage<P: Painter> {
    commands: Sender<Command<P>>,
    shared: Arc<Shared>,
    _thread: JoinHandle<()>,
}

impl<P: Painter> Stage<P> {
    /// Starts the render thread with `painter`, trying `backends` in order (at least one).
    pub fn start(painter: P, backends: &[Backend]) -> Result<Stage<P>, Failure>
    where
        P: Send,
    {
        Stage::start_with(move || painter, backends)
    }

    /// Starts the render thread with the painter `make` makes on it.
    pub fn start_with(make: impl FnOnce() -> P + Send + 'static, backends: &[Backend]) -> Result<Stage<P>, Failure> {
        if backends.is_empty() {
            return Err(Failure::error("a stage needs at least one backend"));
        }
        let shared = Arc::new(Shared { measuring: AtomicBool::new(false), status: Mutex::new(Status::default()), changed: Condvar::new(), listener: Mutex::new(None) });
        let (commands, received) = mpsc::channel();
        let thread_shared = shared.clone();
        let backends = backends.to_vec();
        // The painter's wake: one `Wake` command in the channel however many wakes come before the thread takes it.
        let pending = Arc::new(AtomicBool::new(false));
        let (sender, flag) = (commands.clone(), pending.clone());
        let wake: Wake = Arc::new(move || {
            if !flag.swap(true, Ordering::SeqCst) {
                let _ = sender.send(Command::Wake);
            }
        });
        let thread = std::thread::Builder::new()
            .name("styk-render".into())
            .spawn(move || run(make, backends, received, thread_shared, wake, pending))
            .map_err(|e| Failure::Error(format!("could not start the render thread: {e}")))?;
        Ok(Stage { commands, shared, _thread: thread })
    }

    fn send(&self, command: Command<P>) -> Result<(), Failure> {
        self.commands.send(command).map_err(|_| self.stopped_failure())
    }

    fn stopped_failure(&self) -> Failure {
        self.shared.status().failure.unwrap_or_else(|| Failure::error("the stage is closed"))
    }

    /// Calls `listener` on the render thread with what happens (see [`Event`]). It must return quickly and never wait for
    /// the host's main thread, which may be waiting in [`Stage::detach`].
    pub fn set_listener(&self, listener: Option<Listener>) {
        *self.shared.listener.lock().unwrap_or_else(|e| e.into_inner()) = listener;
    }

    /// Draws on `window` from now on, at `size` pixels. Returns at once.
    pub fn attach(&self, window: Box<dyn Window>, size: [u32; 2]) -> Result<(), Failure> {
        self.send(Command::Attach(window, size))
    }

    pub fn resize(&self, size: [u32; 2]) -> Result<(), Failure> {
        self.send(Command::Resize(size))
    }

    /// Lets go of the window: returns once the render thread has dropped the surface and the window (it finishes the frame
    /// it is drawing first), or after `timeout`. True when it let go in time, or had stopped. The only call that waits.
    pub fn detach(&self, timeout: Duration) -> bool {
        let (done, wait) = mpsc::sync_channel(1);
        if self.commands.send(Command::Detach(done)).is_err() {
            return true;
        }
        // A thread that stops drops the command, and with it the sender: the wait ends then too.
        !matches!(wait.recv_timeout(timeout), Err(RecvTimeoutError::Timeout))
    }

    /// Changes the painter on the render thread (what it shows); the stage draws again afterwards.
    pub fn update(&self, change: impl FnOnce(&mut P) + Send + 'static) -> Result<(), Failure> {
        self.send(Command::Update(Box::new(change)))
    }

    /// Like update, for isolated absolute playhead requests. Never use for
    /// edits, relative steps, compound messages or input with side effects.
    pub(crate) fn scrub(&self, change: impl FnOnce(&mut P) + Send + 'static) -> Result<(), Failure> {
        self.send(Command::Scrub(Box::new(change)))
    }

    /// Releases the graphics device if no window is attached (the system is short of memory). The next attach makes one.
    pub fn trim(&self) -> Result<(), Failure> {
        self.send(Command::Trim)
    }

    /// Destroys the device as a driver reset would (the tests of what a lost device does).
    pub fn lose_device(&self) -> Result<(), Failure> {
        self.send(Command::LoseDevice)
    }

    /// Panics on the render thread (the tests of what a panic does).
    pub fn fail_for_test(&self, message: &str) -> Result<(), Failure> {
        self.send(Command::Fail(message.to_string()))
    }

    /// Makes `backend` fail to open from now on, as a driver that refuses it would (the tests of falling through to the next
    /// backend). Sent before a window is attached, the stage's first open meets it.
    pub fn refuse_for_test(&self, backend: Backend) -> Result<(), Failure> {
        self.send(Command::Refuse(backend))
    }

    pub fn status(&self) -> Status {
        self.shared.status()
    }

    /// Opt in on a test's first read. A snapshot never queues a command or forces a redraw.
    pub fn measured(&self) -> Status {
        self.shared.measuring.store(true, Ordering::Relaxed);
        self.status()
    }

    /// Stops the render thread and waits up to `timeout` until it has released everything it held; true when it had. For
    /// tests and tools: a host's main thread drops the stage instead, which does not wait.
    pub fn close(self, timeout: Duration) -> bool {
        self.stop(timeout)
    }

    /// [`Stage::close`] for a stage others share (the application core's): the stage stays, stopped.
    pub fn stop(&self, timeout: Duration) -> bool {
        let _ = self.commands.send(Command::Stop);
        self.wait(timeout, |status| status.stopped).stopped
    }

    /// Waits up to `timeout` until `until` holds for the status, or the stage stops; returns the status then.
    pub fn wait(&self, timeout: Duration, until: impl Fn(&Status) -> bool) -> Status {
        let deadline = Instant::now() + timeout;
        let mut status = self.shared.status.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if until(&status) || status.stopped {
                return status.clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return status.clone();
            }
            status = self.shared.changed.wait_timeout(status, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl<P: Painter> Drop for Stage<P> {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

/// A window the stage holds, counted while it does.
struct Held {
    window: Box<dyn Window>,
    _count: Counted,
}

/// The surface, or for a window without handles the texture frames are drawn into.
enum Target {
    Surface { surface: wgpu::Surface<'static>, config: wgpu::SurfaceConfiguration, _count: Counted },
    Texture { texture: wgpu::Texture },
}

/// A device and what is made on the window with it. Fields drop in order: the target before the device.
struct GpuState {
    target: Option<Target>,
    queue: wgpu::Queue,
    device: wgpu::Device,
    adapter: wgpu::Adapter,
    instance: wgpu::Instance,
    backend: Backend,
    format: wgpu::TextureFormat,
    adapter_name: String,
    lost: Arc<OnceLock<String>>,
    errors: Arc<Mutex<Vec<String>>>,
    _count: Counted,
}

/// Errors kept of the ones nobody captured, at most.
const KEPT_ERRORS: usize = 16;

// Android emulator 37.3.10 / API 36.1: vkQueueSubmit crashes in vulkan.ranchu.so before
// wgpu can report a lost device, both with SwiftShader and a forwarded RTX GPU. Reject the
// affected virtual driver, not the underlying vendor, and use the normal GLES / CPU fallback.
// Driver strings may be absent when VK_KHR_driver_properties is not available.
fn broken_virtual_queue(backend: Backend, name: &str, driver: &str) -> bool {
    backend == Backend::Vulkan && name.starts_with("Goldfish GFXStream (") && (driver.is_empty() || driver.starts_with("Mesa 24.2 "))
}

/// A surface can fail to configure while waiting for the GPU to go idle, even with a valid size and format.
/// wgpu signals this through the device, not the return value. A subsequent acquisition can *panic* if that
/// surface never obtained its own error sink. Capture the failure here, before publishing a new target, and
/// route a failed resize through the same bounded recovery as device loss. Only setup/reconfiguration does
/// this work, never an ordinary frame. All scopes must be popped, including when a previous pop found an error.
fn configure_window(device: &wgpu::Device, lost: &OnceLock<String>, configure: impl FnOnce()) -> Result<(), String> {
    if let Some(reason) = lost.get() { return Err(reason.clone()); }
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    configure();
    let errors = [pollster::block_on(validation.pop()), pollster::block_on(internal.pop()), pollster::block_on(memory.pop())];
    if let Some(error) = errors.into_iter().flatten().next() {
        let _ = lost.set(format!("surface configuration failed: {error}"));
    }
    lost.get().map_or(Ok(()), |reason| Err(reason.clone()))
}

impl GpuState {
    fn open(backend: Backend, window: &dyn Window, size: [u32; 2]) -> Result<GpuState, String> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backend.wgpu_backends();
        let instance = wgpu::Instance::new(descriptor);
        let surface = match window.handles() {
            // SAFETY: the window outlives the surface: the stage drops the target before it lets go of the window.
            Some((raw_window_handle, raw_display_handle)) => Some(unsafe {
                instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle { raw_display_handle: Some(raw_display_handle), raw_window_handle })
            }
            .map_err(|e| format!("no surface ({e})"))?),
            None => None,
        };
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: surface.as_ref(),
            ..Default::default()
        }))
        .map_err(|e| format!("no adapter ({e})"))?;
        let info = adapter.get_info();
        if broken_virtual_queue(backend, &info.name, &info.driver_info) {
            return Err(format!("{} has an unsafe virtual Vulkan queue", info.name));
        }
        let adapter_name = info.name;
        // The limits the browser's stage asks for: what WebGL2 and every GLES 3 device give, at the adapter's sizes.
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("styk android stage"),
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        }))
        .map_err(|e| format!("no device ({e})"))?;
        let lost: Arc<OnceLock<String>> = Arc::default();
        let reason = lost.clone();
        device.set_device_lost_callback(move |why, message| {
            let _ = reason.set(format!("{why:?}: {message}"));
        });
        let errors: Arc<Mutex<Vec<String>>> = Arc::default();
        let (kept, exhausted) = (errors.clone(), lost.clone());
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            if matches!(error, wgpu::Error::OutOfMemory { .. }) {
                let _ = exhausted.set(format!("out of memory: {error}"));
            }
            let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
            if kept.len() < KEPT_ERRORS {
                kept.push(error.to_string());
            }
        }));
        let format = match &surface {
            Some(surface) => choose_format(&surface.get_capabilities(&adapter).formats).ok_or("the surface offers no linear RGBA8 or BGRA8 format")?,
            None => wgpu::TextureFormat::Rgba8Unorm,
        };
        let mut state = GpuState { target: None, queue, device, adapter, instance, backend, format, adapter_name, lost, errors, _count: Counted::new(&DEVICES) };
        state.target = Some(match surface {
            Some(surface) => state.configure(surface, size)?,
            None => state.texture(size),
        });
        Ok(state)
    }

    /// Makes the target for a window on this device (after a detach): `Err` when it cannot or its format differs, and a new
    /// device must be made instead.
    fn attach(&mut self, window: &dyn Window, size: [u32; 2]) -> Result<(), String> {
        self.target = None;
        self.target = Some(match window.handles() {
            Some((raw_window_handle, raw_display_handle)) => {
                // SAFETY: as in `open`.
                let surface = unsafe { self.instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle { raw_display_handle: Some(raw_display_handle), raw_window_handle }) }
                    .map_err(|e| format!("no surface ({e})"))?;
                if !self.adapter.is_surface_supported(&surface) {
                    return Err("the device cannot draw on the new surface".into());
                }
                if choose_format(&surface.get_capabilities(&self.adapter).formats) != Some(self.format) {
                    return Err("the new surface takes another format".into());
                }
                self.configure(surface, size)?
            }
            None => self.texture(size),
        });
        Ok(())
    }

    fn configure(&self, surface: wgpu::Surface<'static>, size: [u32; 2]) -> Result<Target, String> {
        let capabilities = surface.get_capabilities(&self.adapter);
        let alpha_mode = [wgpu::CompositeAlphaMode::Opaque, wgpu::CompositeAlphaMode::Inherit]
            .into_iter()
            .find(|mode| capabilities.alpha_modes.contains(mode))
            .or(capabilities.alpha_modes.first().copied())
            .ok_or("the surface offers no alpha mode")?;
        let limit = self.device.limits().max_texture_dimension_2d;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: self.format,
            width: size[0].clamp(1, limit),
            height: size[1].clamp(1, limit),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
            color_space: Default::default(),
        };
        configure_window(&self.device, &self.lost, || surface.configure(&self.device, &config))?;
        Ok(Target::Surface { surface, config, _count: Counted::new(&SURFACES) })
    }

    fn texture(&self, size: [u32; 2]) -> Target {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("styk android target"),
            size: wgpu::Extent3d { width: size[0].max(1), height: size[1].max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Target::Texture { texture }
    }

    fn resize(&mut self, size: [u32; 2]) {
        let limit = self.device.limits().max_texture_dimension_2d;
        let size = [size[0].clamp(1, limit), size[1].clamp(1, limit)];
        match &mut self.target {
            Some(Target::Surface { surface, config, .. }) => {
                if [config.width, config.height] != size {
                    (config.width, config.height) = (size[0], size[1]);
                    // The loop checks lost devices after draining resize commands and before acquiring.
                    let _ = configure_window(&self.device, &self.lost, || surface.configure(&self.device, config));
                }
            }
            Some(Target::Texture { .. }) => self.target = Some(self.texture(size)),
            None => {}
        }
    }

    fn gpu(&self) -> Gpu<'_> {
        Gpu { device: &self.device, queue: &self.queue, format: self.format, backend: self.backend }
    }

    /// Why the device is lost, once it is (wgpu reports it while it is polled).
    fn lost(&self) -> Option<String> {
        let _ = self.device.poll(wgpu::PollType::Poll);
        self.lost.get().cloned()
    }

    fn take_errors(&self) -> Vec<String> {
        std::mem::take(&mut *self.errors.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// An 8-bit format the frame's bytes reach the window in unchanged: never an sRGB one, which would encode them again.
fn choose_format(formats: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
    use wgpu::TextureFormat as F;
    [F::Rgba8Unorm, F::Bgra8Unorm].into_iter().find(|f| formats.contains(f))
}

/// What a frame drawn with the GPU came to.
enum Drawn {
    /// Nothing changed in a retained window. Do not count this as a frame.
    Retained,
    /// Presented. A suboptimal surface was reconfigured after this post;
    /// its next demand needs a real draw even when the picture is unchanged.
    Presented { reconfigured: bool },
    /// Not drawn: retry after this interval, sooner if the host sends a command.
    Later(Duration),
}

struct RenderThread<P: Painter> {
    shared: Arc<Shared>,
    backends: Vec<Backend>,
    /// Backends this stage could not open, or whose device kept being lost.
    unusable: Vec<Backend>,
    painter: P,
    // Drop order: the GPU (and its target) before the window.
    gpu: Option<GpuState>,
    window: Option<Held>,
    cpu: bool,
    size: [u32; 2],
    /// Configure only the last extent of a batch, before the next draw.
    resize_pending: bool,
    /// A frame is to be drawn.
    dirty: bool,
    /// The last attempt drew nothing: how long to wait before the next.
    retry_after: Option<Duration>,
    /// Nothing can draw on this device: the thread answers commands and draws nothing.
    failed: bool,
    losses: VecDeque<Instant>,
    /// A `Wake` is in the channel.
    pending: Arc<AtomicBool>,
    /// Backends a test made fail to open (`Stage::refuse_for_test`).
    refused: Vec<Backend>,
}

fn run<P: Painter>(make: impl FnOnce() -> P, backends: Vec<Backend>, commands: Receiver<Command<P>>, shared: Arc<Shared>, wake: Wake, pending: Arc<AtomicBool>) {
    let painter = match failure::catch(|| Ok(make())) {
        Ok(painter) => painter,
        Err(failure) => {
            shared.update(|status| (status.failure, status.stopped) = (Some(failure.clone()), true), Some(Event::Failed(failure.clone())));
            return;
        }
    };
    let mut thread = RenderThread { shared: shared.clone(), backends, unusable: Vec::new(), painter, gpu: None, window: None, cpu: false, size: [1, 1], resize_pending: false, dirty: false, retry_after: None, failed: false, losses: VecDeque::new(), pending, refused: Vec::new() };
    let result = failure::catch(|| {
        thread.painter.started(wake);
        thread.serve(&commands);
        Ok(())
    });
    // Whatever happened, what the thread holds is released here, on it: the painter's GPU objects, the device, the surface,
    // then the window.
    let released = failure::catch(|| {
        thread.release();
        Ok(())
    });
    let failure = result.err().or(released.err());
    let event = failure.clone().map(Event::Failed);
    // In this order: the failure is there for every call refused from now on; the commands are refused from now on (and the
    // ones still queued, a Detach among them, dropped, so that every waiter returns); then the stage says it stopped. A call
    // can never be queued to a thread that has stopped.
    shared.update(
        |status| {
            status.attached = false;
            if status.failure.is_none() {
                status.failure = failure.clone();
            }
        },
        None,
    );
    drop(commands);
    shared.update(|status| status.stopped = true, event);
}

impl<P: Painter> RenderThread<P> {
    fn serve(&mut self, commands: &Receiver<Command<P>>) {
        loop {
            // Sleep until the first relevant event. A CPU window has no device
            // watchdog; neither a watchdog nor a busy redraw loop is a timer.
            // Work that is already due gets one millisecond to avoid spinning
            // while a host service is completing an asynchronous receipt.
            let clock = self.painter.wake_after().map(|delay| delay.max(Duration::from_millis(1)));
            let redraw = (self.dirty && self.window.is_some() && !self.failed)
                .then_some(self.retry_after.unwrap_or(Duration::ZERO));
            let health = self.gpu.is_some().then_some(DEVICE_POLL);
            let delay = [clock, redraw, health].into_iter().flatten().min();
            let command = match delay {
                Some(Duration::ZERO) => match commands.try_recv() {
                    Ok(command) => Some(command),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return,
                },
                Some(wait) => match commands.recv_timeout(wait) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        // turn() below advances the transport. Prepare even if
                        // no other producer has invalidated the old picture.
                        if clock == Some(wait) {
                            self.dirty = true;
                        }
                        None
                    }
                },
                None => match commands.recv() {
                    Ok(command) => Some(command),
                    Err(_) => return,
                },
            };
            // Drain before drawing so a queued detach never waits for a moot
            // frame. Contiguous absolute scrubs in one turn cannot all reach the
            // display. Keep the final one before *each* other command: the next
            // stroke, undo, save, query or resize sees exactly the intended tick.
            let mut last_scrub = None;
            for command in command.into_iter().chain(commands.try_iter()) {
                if matches!(command, Command::Scrub(_)) {
                    last_scrub = Some(command);
                    continue;
                }
                if let Some(scrub) = last_scrub.take() { self.handle(scrub); }
                if !self.handle(command) { return; }
            }
            if let Some(scrub) = last_scrub { self.handle(scrub); }
            if self.painter.turn() {
                self.dirty = true;
                self.retry_after = None;
            }
            // Insets, a sheet or a quick A -> B -> A layout can queue many
            // extents in one turn. Reconfiguring each intermediate surface
            // stalls on the GPU and can block a pending detach.
            if std::mem::take(&mut self.resize_pending) && let Some(gpu) = &mut self.gpu {
                gpu.resize(self.size);
            }
            self.check_device();
            if self.dirty && self.window.is_some() && !self.failed {
                self.draw();
            }
        }
    }

    /// Handles one command: false to stop.
    fn handle(&mut self, command: Command<P>) -> bool {
        match command {
            Command::Attach(window, size) => {
                self.let_go_of_window();
                self.window = Some(Held { window, _count: Counted::new(&WINDOWS) });
                self.size = [size[0].max(1), size[1].max(1)];
                self.open();
                self.dirty = true;
                self.retry_after = None;
                let size = self.size;
                self.shared.update(|status| (status.attached, status.size) = (true, size), None);
                self.painter.surface(true);
            }
            Command::Resize(size) => {
                let next = [size[0].max(1), size[1].max(1)];
                if self.size != next {
                    self.size = next;
                    self.painter.invalidate_picture();
                    self.resize_pending = true;
                }
                self.dirty = true;
                self.retry_after = None;
                let size = self.size;
                self.shared.update(|status| status.size = size, None);
            }
            Command::Detach(done) => {
                self.let_go_of_window();
                self.shared.update(|status| status.attached = false, None);
                // Android's surfaceDestroyed waits for this answer: the painter hears of it after.
                let _ = done.send(());
                self.painter.surface(false);
            }
            Command::Update(change) | Command::Scrub(change) => {
                change(&mut self.painter);
                self.dirty = true;
                self.retry_after = None;
                self.shared.update(|status| status.error = None, None);
            }
            Command::Wake => self.pending.store(false, Ordering::SeqCst),
            Command::LoseDevice => {
                if let Some(gpu) = &self.gpu {
                    gpu.device.destroy();
                }
            }
            Command::Trim => {
                if self.window.is_none() && self.gpu.is_some() {
                    self.painter.gpu_gone();
                    self.gpu = None;
                    self.shared.update(|status| (status.backend, status.adapter) = (None, String::new()), None);
                }
            }
            Command::Fail(message) => panic!("{message}"),
            Command::Refuse(backend) => self.refused.push(backend),
            Command::Stop => return false,
        }
        true
    }

    /// Drops the surface (keeping the device) and the window, in that order.
    fn let_go_of_window(&mut self) {
        self.resize_pending = false;
        if let Some(gpu) = &mut self.gpu {
            gpu.target = None;
        }
        self.window = None;
    }

    /// Opens what draws on the attached window: a target on the device kept from before, or the first backend that opens.
    fn open(&mut self) {
        let Some(held) = &self.window else { return };
        if self.cpu {
            return;
        }
        if let Some(gpu) = &mut self.gpu {
            match gpu.attach(held.window.as_ref(), self.size) {
                Ok(()) => return,
                Err(reason) => {
                    log::warn(&format!("a new device: {reason}"));
                    self.painter.gpu_gone();
                    self.gpu = None;
                }
            }
        }
        let mut reasons = Vec::new();
        for backend in self.backends.clone() {
            if self.unusable.contains(&backend) {
                continue;
            }
            if backend == Backend::Cpu {
                self.cpu = true;
                self.shared.update(|status| (status.backend, status.adapter) = (Some(Backend::Cpu), "styk-raster".into()), Some(Event::Opened(Backend::Cpu, "styk-raster".into())));
                return;
            }
            let window = self.window.as_ref().map(|held| held.window.as_ref()).expect("attached");
            let opened = if self.refused.contains(&backend) { Err("a test made it fail to open".to_string()) } else { GpuState::open(backend, window, self.size) };
            match opened {
                Ok(gpu) => {
                    self.painter.gpu_ready(&gpu.gpu());
                    let adapter = gpu.adapter_name.clone();
                    self.gpu = Some(gpu);
                    self.shared.update(|status| (status.backend, status.adapter) = (Some(backend), adapter.clone()), Some(Event::Opened(backend, adapter.clone())));
                    return;
                }
                Err(reason) => {
                    log::warn(&format!("{backend:?} could not be opened: {reason}"));
                    self.unusable.push(backend);
                    // A failed reopen retires this backend for good. Its previous losses aren't the next GPU's.
                    self.losses.clear();
                    reasons.push(format!("{backend:?}: {reason}"));
                    self.shared.update(|_| {}, Some(Event::Refused(backend, reason)));
                }
            }
        }
        self.failed = true;
        let failure = Failure::Error(format!("nothing can draw on this device ({})", if reasons.is_empty() { "every backend was refused before".into() } else { reasons.join("; ") }));
        self.shared.update(|status| status.failure = Some(failure.clone()), Some(Event::Failed(failure.clone())));
    }

    /// A lost device is reported and replaced; uncaptured errors are logged.
    fn check_device(&mut self) {
        let Some(gpu) = &self.gpu else { return };
        for error in gpu.take_errors() {
            log::warn(&format!("graphics error: {error}"));
        }
        let Some(reason) = gpu.lost() else { return };
        let backend = gpu.backend;
        log::warn(&format!("the graphics device was lost: {reason}"));
        self.painter.gpu_gone();
        self.gpu = None;
        let now = Instant::now();
        self.losses.push_back(now);
        while self.losses.front().is_some_and(|at| now.duration_since(*at) > LOSS_WINDOW) {
            self.losses.pop_front();
        }
        if self.losses.len() >= LOSSES {
            self.unusable.push(backend);
            self.losses.clear();
        }
        self.shared.update(|status| (status.device_losses, status.backend, status.adapter) = (status.device_losses + 1, None, String::new()), Some(Event::DeviceLost(reason)));
        if self.window.is_some() {
            self.open();
            self.dirty = true;
            self.retry_after = None;
        }
    }

    fn draw(&mut self) {
        let started = Instant::now();
        let outcome = if self.gpu.as_ref().is_some_and(|gpu| gpu.target.is_none()) {
            // The kept device could not make a surface on this window: a new device.
            self.painter.gpu_gone();
            self.gpu = None;
            self.open();
            Ok(Drawn::Later(POLL))
        } else if self.gpu.is_some() {
            self.draw_gpu()
        } else if self.cpu {
            self.draw_cpu()
        } else {
            Ok(Drawn::Later(POLL))
        };
        match outcome {
            Ok(Drawn::Retained) => {
                self.dirty = false;
                self.retry_after = None;
            }
            Ok(Drawn::Presented { reconfigured }) => {
                self.painter.submitted(self.cpu);
                if reconfigured { self.painter.invalidate_picture(); }
                self.dirty = false;
                self.retry_after = None;
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                let timings = self.shared.measuring.load(Ordering::Relaxed).then(|| self.painter.picture_timings()).flatten();
                self.shared.update(|status| {
                    status.presented += 1;
                    status.draw_ms = ms;
                    status.picture_ms = timings;
                }, None);
            }
            Ok(Drawn::Later(delay)) => self.retry_after = Some(delay),
            Err(error) => {
                // Reported once and kept until the painter changes: no retry loop on a failed document.
                self.dirty = false;
                self.retry_after = None;
                log::warn(&format!("the frame could not be drawn: {error}"));
                self.shared.update(|status| status.error = Some(error), None);
            }
        }
    }

    fn draw_gpu(&mut self) -> Result<Drawn, Failure> {
        let size = self.size;
        let gpu = self.gpu.as_mut().expect("a device");
        if !self.painter.prepare(Some(&gpu.gpu()), size)? {
            return Ok(Drawn::Later(POLL));
        }
        if self.painter.picture_retained() {
            return Ok(Drawn::Retained);
        }
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("styk android frame") });
        match gpu.target.as_ref().expect("an attached window has a target") {
            Target::Surface { surface, config, .. } => {
                let (texture, suboptimal) = match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(texture) => (texture, false),
                    wgpu::CurrentSurfaceTexture::Suboptimal(texture) => (texture, true),
                    wgpu::CurrentSurfaceTexture::Outdated => {
                        self.painter.invalidate_picture();
                        let _ = configure_window(&gpu.device, &gpu.lost, || surface.configure(&gpu.device, config));
                        return Ok(Drawn::Later(POLL));
                    }
                    wgpu::CurrentSurfaceTexture::Lost => return Ok(self.remake_surface()),
                    wgpu::CurrentSurfaceTexture::Timeout => return Ok(Drawn::Later(POLL)),
                    wgpu::CurrentSurfaceTexture::Occluded => return Ok(Drawn::Later(OCCLUDED_POLL)),
                    wgpu::CurrentSurfaceTexture::Validation => {
                        // Retrying the same invalid configuration forever burns CPU and never presents. Recover with
                        // the normal device-loss budget, including backend fallback if acquisition keeps failing.
                        let _ = gpu.lost.set("surface acquisition failed validation".into());
                        return Ok(Drawn::Later(POLL));
                    }
                };
                let view = texture.texture.create_view(&Default::default());
                self.painter.paint_gpu(&gpu.gpu(), &mut encoder, &view, [config.width, config.height]);
                gpu.queue.submit([encoder.finish()]);
                gpu.queue.present(texture);
                if suboptimal {
                    let _ = configure_window(&gpu.device, &gpu.lost, || surface.configure(&gpu.device, config));
                    return Ok(Drawn::Presented { reconfigured: true });
                }
            }
            Target::Texture { texture } => {
                let view = texture.create_view(&Default::default());
                self.painter.paint_gpu(&gpu.gpu(), &mut encoder, &view, size);
                gpu.queue.submit([encoder.finish()]);
                let (width, height, pixels) = styk_render::read_frame(&gpu.device, &gpu.queue, texture);
                let window = self.window.as_mut().map(|held| held.window.as_mut()).expect("attached");
                window.post(&pixels, [width, height]).map_err(Failure::Error)?;
            }
        }
        Ok(Drawn::Presented { reconfigured: false })
    }

    /// The surface is gone but the window is not: a new surface on the same window, and the frame drawn on it next.
    fn remake_surface(&mut self) -> Drawn {
        self.painter.invalidate_picture();
        let window = self.window.as_ref().map(|held| held.window.as_ref()).expect("attached");
        let gpu = self.gpu.as_mut().expect("a device");
        if let Err(reason) = gpu.attach(window, self.size) {
            log::warn(&format!("the surface could not be made again: {reason}"));
        }
        Drawn::Later(POLL)
    }

    fn draw_cpu(&mut self) -> Result<Drawn, Failure> {
        let size = self.size;
        if !self.painter.prepare(None, size)? {
            return Ok(Drawn::Later(POLL));
        }
        if self.painter.picture_retained() {
            return Ok(Drawn::Retained);
        }
        let pixels = self.painter.paint_cpu(size);
        let window = self.window.as_mut().map(|held| held.window.as_mut()).expect("attached");
        window.post(&pixels, size).map_err(Failure::Error)?;
        Ok(Drawn::Presented { reconfigured: false })
    }

    fn release(&mut self) {
        if self.gpu.is_some() {
            self.painter.gpu_gone();
        }
        self.gpu = None;
        self.window = None;
    }
}

/// Where the stage's warnings go: logcat on Android, standard error elsewhere.
mod log {
    pub fn warn(message: &str) {
        #[cfg(target_os = "android")]
        ::log::warn!("{message}");
        #[cfg(not(target_os = "android"))]
        eprintln!("styk stage: {message}");
    }
}

#[cfg(test)]
mod tests;
