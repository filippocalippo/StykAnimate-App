//! One paint worker, one engine renderer, the interface's last complete picture.
//! No renderer preparation, CPU frame ownership or GPU wait crosses to the UI.
use super::{Host, PaintKey};
use crate::frames::{self, WorkerFrame, WorkerTicket};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use styk_render::{RenderedFrame, Renderer, ViewParams, wgpu};
use styk_services::{Clock, SpawnError, Spawner};

mod pictures;
#[cfg(test)]
mod tests;

/// Engine renderers made ahead of any stage (`warm`), for the first paint worker on the same device and format to take.
/// Making one compiles the engine's shaders (over a second with Windows' shader compiler) and depends on no document,
/// so a window starts it as soon as it has its device and a project's first picture no longer waits for it.
static WARM: Mutex<Vec<Warming>> = Mutex::new(Vec::new());

struct Warming {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    made: std::sync::mpsc::Receiver<Renderer>,
}

/// Starts making the engine renderer a stage on `device` drawing in `format` will need, on a worker of its own. Once per
/// device and format; nothing waits for it but the paint worker that takes it.
pub fn warm(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, spawner: &dyn Spawner) {
    let mut warm = WARM.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if warm.iter().any(|warming| warming.device == *device && warming.format == format) {
        return;
    }
    let (send, made) = std::sync::mpsc::sync_channel(1);
    let (device_for, queue_for) = (device.clone(), queue.clone());
    if spawner.spawn("styk-stage-warm", Box::new(move || drop(send.send(make_renderer(&device_for, &queue_for, format))))).is_ok() {
        warm.push(Warming { device: device.clone(), format, made });
    }
}

/// The renderer `warm` made for this device and format, waiting (on the paint worker) for it to be finished.
fn take_warm(device: &wgpu::Device, format: wgpu::TextureFormat) -> Option<Renderer> {
    let warming = {
        let mut warm = WARM.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let index = warm.iter().position(|warming| warming.device == *device && warming.format == format)?;
        warm.swap_remove(index)
    };
    warming.made.recv().ok()
}

fn make_renderer(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Renderer {
    let mut renderer = Renderer::new(device, queue, format);
    renderer.set_exact_sizes(true);
    renderer
}

#[derive(Clone, Copy, Debug)]
pub struct PaintLimits {
    /// All output pictures together: shown, unpublished and recycled (three).
    pub output_bytes: u64,
    /// Resident sprite pixels; a whole visible working set is admitted or refused.
    pub sprite_bytes: u64,
    /// Layer, effect, glyph, geometry and upload resources, including replacement overlap.
    pub working_bytes: u64,
}
impl Default for PaintLimits {
    fn default() -> Self {
        Self {
            output_bytes: 192 << 20,
            sprite_bytes: 512 << 20,
            working_bytes: 1024 << 20,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaintError {
    Frame(frames::Error),
    Budget { required: u64, limit: u64 },
    Device(String),
    Decode,
    Closed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaintStatus {
    Pending,
    Ready,
    Failed(PaintError),
    Closed,
}

// One owning pointer per slot. An exchange transfers exclusive ownership; no
// dereference occurs while a pointer is still published. No ABA/CAS loop.
struct Slot<T>(AtomicPtr<T>);
impl<T> Slot<T> {
    fn new() -> Self {
        Self(AtomicPtr::new(ptr::null_mut()))
    }
    fn replace(&self, value: Option<Box<T>>) -> Option<Box<T>> {
        let old = self.0.swap(
            value.map_or(ptr::null_mut(), Box::into_raw),
            Ordering::AcqRel,
        );
        if old.is_null() {
            None
        } else {
            // SAFETY: swap removed the sole published owner of this allocation.
            Some(unsafe { Box::from_raw(old) })
        }
    }
    fn take(&self) -> Option<Box<T>> {
        self.replace(None)
    }
}
// SAFETY: the slot transfers T, it never provides a shared reference to T.
unsafe impl<T: Send> Send for Slot<T> {}
unsafe impl<T: Send> Sync for Slot<T> {}
impl<T> Drop for Slot<T> {
    fn drop(&mut self) {
        drop(self.take());
    }
}

#[derive(Clone)]
struct Ticket {
    frame: WorkerTicket,
    key: PaintKey,
    serial: u64,
}
impl Ticket {
    fn current(&self) -> bool {
        // A newer demand does not end a picture that is being painted: it is finished and shown, and the newer one
        // follows it. Aborting on every change starves a scrub or a pan whose pictures take longer than the gap
        // between two inputs. Only a new revision, a cancellation or a close ends it.
        self.frame.alive()
    }
    fn identity(&self) -> (u64, u64, u64, u64) {
        let (document, epoch, stamp) = self.frame.identity();
        (document, epoch, stamp, self.serial)
    }
    fn key(&self) -> &PaintKey {
        &self.key
    }
    fn read(&self) -> Result<Option<WorkerFrame>, frames::Error> {
        self.frame.read()
    }
}

struct Picture {
    ticket: Ticket,
    frame: RenderedFrame,
    paint_ms: f64,
    /// How long its frame took to build on the scheduler.
    prepare_ms: f32,
    /// From the frame's request to it being complete on the scheduler, queue and snapshot included.
    latency_ms: f32,
    /// The joint handles made with its frame.
    handles: Option<Arc<styk_eval::picking::Handles>>,
    /// The scene's camera at its frame (the camera outline is placed with it).
    camera: Option<styk_eval::doc::Camera>,
    /// Where the document was painted: document units to device pixels (`[a, b, c, d, e, f]`).
    matrix: [f64; 6],
    /// Painting, by phase: planning, pictures (uploads and decodes waited for), recording and submitting, the GPU.
    phases: [f32; 4],
}
struct Delivery {
    ticket: Option<Ticket>,
    picture: Result<Picture, PaintError>,
}
/// Pictures the interface hands back to the worker. At most three pictures exist (on show, published, being
/// painted), so at most two can be on their way back at once; one more slot is spare.
const RETURNS: usize = 3;

struct Shared {
    request: Slot<Ticket>,
    /// The newest finished picture the interface has not taken. The worker replaces one the interface never took
    /// (and recycles it) instead of waiting for it to be taken: painting never waits for the interface.
    ready: Slot<Delivery>,
    returned: [Slot<Delivery>; RETURNS],
    shutdown_frame: Slot<Delivery>,
    closed: AtomicBool,
    exited: AtomicBool,
    changed: Condvar,
    /// Whether something happened since the worker last looked. Set and read under `idle`, so a kick between the
    /// worker's last look and its wait is never lost to the timeout.
    idle: Mutex<bool>,
    wake: frames::Wake,
    #[cfg(test)]
    probe: tests::Probe,
}
impl Shared {
    // Only the worker waits; the timeout covers notify-before-wait and scheduler
    // progress without adding a callback/lock to every scheduler completion.
    fn wait(&self) {
        #[cfg(test)]
        self.probe.waiting();
        if let Ok(mut kicked) = self.idle.lock() {
            if !*kicked {
                // The timeout is a floor under a missed notification, not the pace: every producer kicks.
                if let Ok((guard, _)) = self.changed.wait_timeout(kicked, Duration::from_millis(4)) {
                    kicked = guard;
                } else {
                    return;
                }
            }
            *kicked = false;
        }
    }

    /// Like `wait`, for at most `limit`: the pace of the GPU-completion loop.
    fn wait_for(&self, limit: Duration) {
        #[cfg(test)]
        self.probe.waiting();
        if let Ok(mut kicked) = self.idle.lock() {
            if !*kicked {
                if let Ok((guard, _)) = self.changed.wait_timeout(kicked, limit) {
                    kicked = guard;
                } else {
                    return;
                }
            }
            *kicked = false;
        }
    }

    /// Wakes the worker: a new request, an acknowledged picture, a finished frame, completed GPU work, a close.
    /// The lock is only ever held for these few instructions, by either side.
    fn kick(&self) {
        if let Ok(mut kicked) = self.idle.lock() {
            *kicked = true;
        }
        self.changed.notify_one();
    }
}

pub struct Painter {
    shared: Arc<Shared>,
    /// Whether the frame scheduler already wakes this painter's worker.
    listening: bool,
    shown: Option<Box<Delivery>>,
    requested: Option<(u64, u64, u64, u64)>,
    status: PaintStatus,
    /// Pictures to hand back that found every return slot taken (never expected: kept, not dropped, so no GPU
    /// payload is destroyed on the interface thread).
    giving: Vec<Box<Delivery>>,
}

impl Painter {
    /// Handles must be iced's own device/queue. Creation, decoding and draw
    /// preparation all run through the application's spawner, never here.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        spawner: &dyn Spawner,
        clock: Arc<dyn Clock>,
        wake: frames::Wake,
        limits: PaintLimits,
    ) -> Result<Self, SpawnError> {
        let shared = Arc::new(Shared {
            request: Slot::new(),
            ready: Slot::new(),
            returned: std::array::from_fn(|_| Slot::new()),
            shutdown_frame: Slot::new(),
            closed: AtomicBool::new(false),
            exited: AtomicBool::new(false),
            changed: Condvar::new(),
            idle: Mutex::new(false),
            wake,
            #[cfg(test)]
            probe: tests::Probe::default(),
        });
        let worker = shared.clone();
        let device = device.clone();
        let queue = queue.clone();
        spawner.spawn(
            "styk-stage",
            Box::new(move || run(worker, device, queue, format, clock, limits)),
        )?;
        Ok(Self {
            listening: false,
            shared,
            shown: None,
            requested: None,
            status: PaintStatus::Pending,
            giving: Vec::new(),
        })
    }

    /// Replace an unread request with the newest scheduler ticket. Metadata only.
    pub fn request(&mut self, host: &Host) -> Result<(), PaintError> {
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(PaintError::Closed);
        }
        if !self.listening {
            self.listening = true;
            let worker = Arc::downgrade(&self.shared);
            host.frames().listen(Arc::new(move || {
                if let Some(shared) = worker.upgrade() {
                    shared.kick();
                }
            }));
        }
        let ticket = host
            .frames()
            .stage_ticket()
            .ok_or(PaintError::Frame(frames::Error::InvalidRequest))?;
        let ticket = Ticket {
            key: PaintKey {
                prepared: ticket.key().clone(),
                view: host
                    .presentation
                    .clone()
                    .ok_or(PaintError::Frame(frames::Error::InvalidRequest))?,
            },
            frame: ticket,
            serial: host.navigation.load(Ordering::Acquire),
        };
        if self.requested.is_some_and(|id| id.0 != ticket.identity().0) {
            return Err(PaintError::Device(
                "a painter belongs to one document lifetime".into(),
            ));
        }
        if self.requested == Some(ticket.identity()) && !matches!(self.status, PaintStatus::Failed(_)) {
            return Ok(());
        }
        self.requested = Some(ticket.identity());
        self.status = PaintStatus::Pending;
        drop(self.shared.request.replace(Some(Box::new(ticket))));
        self.shared.kick();
        Ok(())
    }

    /// Takes the newest finished picture, if there is one, and hands the one it replaces back to the worker. A
    /// picture of a frame older than the newest demand (one painted while the newer frame was still being built) is
    /// shown too: it is newer than the one on show. The status is `Ready` once the picture answers the newest demand.
    /// Call after the preceding present's encoder has been submitted.
    pub fn update(&mut self) -> PaintStatus {
        if self.shared.closed.load(Ordering::Acquire) {
            return PaintStatus::Closed;
        }
        let pending = std::mem::take(&mut self.giving);
        for delivery in pending {
            self.give(delivery);
        }
        let Some(mut delivery) = self.shared.ready.take() else {
            return self.status.clone();
        };
        let (alive, answers) = delivery.ticket.as_ref().map_or((false, false), |ticket| {
            let ours = self.requested.is_some_and(|id| id.0 == ticket.identity().0 && id.1 == ticket.identity().1);
            (ours && ticket.current(), self.requested == Some(ticket.identity()))
        });
        if alive && delivery.picture.is_ok() {
            let old = self.shown.replace(delivery);
            if answers {
                self.status = PaintStatus::Ready;
            }
            match old {
                Some(old) => delivery = old,
                None => return self.status.clone(),
            }
        } else if let Err(error) = &delivery.picture
            && answers
            && alive
        {
            self.status = PaintStatus::Failed(error.clone());
        }
        self.give(delivery);
        self.status.clone()
    }

    /// Hands a picture back to the worker, which recycles its output on its own thread.
    fn give(&mut self, delivery: Box<Delivery>) {
        // Single producer: a slot seen empty here stays empty until this thread fills it.
        match self.shared.returned.iter().find(|slot| slot.0.load(Ordering::Acquire).is_null()) {
            Some(slot) => {
                drop(slot.replace(Some(delivery)));
                self.shared.kick();
            }
            None => self.giving.push(delivery),
        }
    }

    /// Three commands to the host's pass; viewport and scissor are the widget's.
    /// Pending frames keep the last complete picture; nothing reads the engine.
    pub fn present(&self, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(picture) = self.shown.as_ref().and_then(|d| d.picture.as_ref().ok()) else {
            return false;
        };
        picture.frame.present(pass);
        #[cfg(feature = "devtools")]
        styk_trace::mark!("stage.present");
        true
    }
    /// Whether the frame of the picture on show was dense (its unselected figures show their origin only).
    pub fn shown_dense(&self) -> Option<bool> {
        Some(self.shown.as_ref()?.picture.as_ref().ok()?.handles.as_ref()?.dense)
    }

    /// The handles of the picture on show, placed at its view in logical stage pixels (radii scaled to its zoom as
    /// today: `clamp(base × zoom, min, max)` with the request's diameters), with the very matrix the picture was painted with.
    pub fn marks(&self) -> Option<Vec<super::Mark>> {
        self.marks_in(None)
    }

    pub(super) fn marks_in(&self, uid: Option<u32>) -> Option<Vec<super::Mark>> {
        let picture = self.shown.as_ref()?.picture.as_ref().ok()?;
        let handles = picture.handles.as_ref()?;
        Some(Self::project_marks(picture.ticket.key(), picture.matrix, handles, uid))
    }

    /// The CPU fallback uses the same prepared scene and projection as the GPU. A phone displaying
    /// one figure's controls must not allocate a copy of every other figure's joint in a dense scene.
    pub(super) fn project_marks(key: &PaintKey, matrix: [f64; 6], handles: &styk_eval::picking::Handles, uid: Option<u32>) -> Vec<super::Mark> {
        let items = match uid {
            None => handles.handles.as_slice(),
            Some(uid) => {
                let Some(group) = handles.groups.iter().find(|group| group.uid == uid) else { return Vec::new() };
                &handles.handles[group.offset..group.offset + group.count]
            }
        };
        let density = key.view.density;
        let [a, b, c, d, e, f] = matrix;
        let zoom = a.hypot(b) / density;
        // On screen a joint is its size at this zoom within the request's smallest and largest diameter (Handle radius).
        let (low, high) = key.prepared.inputs.scene.handles.as_ref().map_or((2.0, 5.0), |request| (f64::from(request.min_diameter) / 2.0, f64::from(request.max_diameter) / 2.0));
        items.iter().map(|handle| super::Mark {
            at: [((a * handle.point[0] + c * handle.point[1] + e) / density) as f32, ((b * handle.point[0] + d * handle.point[1] + f) / density) as f32],
            radius: (handle.screen_radius * zoom).clamp(low, high.max(low)) as f32,
            color: handle.color,
            selected: handle.selected,
            fixed: handle.is_static,
            connector: handle.connector,
            ik: handle.ik,
            uid: handle.uid,
            joint: handle.joint,
        }).collect()
    }

    /// The camera's view of the picture on show (today's `cameraViewport` corners), in logical stage pixels placed with the
    /// matrix that picture was painted with; the canvas itself when the scene has no camera at that frame.
    pub fn camera_corners(&self, canvas: [u32; 2]) -> Option<[[f32; 2]; 4]> {
        let picture = self.shown.as_ref()?.picture.as_ref().ok()?;
        let key = picture.ticket.key();
        let density = key.view.density;
        let [a, b, c, d, e, f] = picture.matrix;
        let [width, height] = canvas;
        let (width, height) = (f64::from(width), f64::from(height));
        let (x, y, scale, angle) = picture.camera.map_or((0.0, 0.0, 1.0, 0.0), |camera| (camera.x, camera.y, camera.scale, camera.angle));
        let (cos, sin) = (angle.cos(), angle.sin());
        let centre = [width / 2.0 + x, height / 2.0 + y];
        Some([[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[u, v]| {
            let (px, py) = (u * width / 2.0, v * height / 2.0);
            let point = [centre[0] + scale * (px * cos - py * sin), centre[1] + scale * (px * sin + py * cos)];
            [((a * point[0] + c * point[1] + e) / density) as f32, ((b * point[0] + d * point[1] + f) / density) as f32]
        }))
    }

    pub(super) fn shown_stamp(&self) -> Option<(u64, u64, u64, u64)> {
        self.shown.as_ref()?.picture.as_ref().ok().map(|p| p.ticket.identity())
    }

    pub fn shown_key(&self) -> Option<&PaintKey> {
        self.shown
            .as_ref()
            .and_then(|d| d.picture.as_ref().ok())
            .map(|p| p.ticket.key())
    }
    /// How long the picture on show took: its frame on the scheduler, then painting it (decodes and GPU included).
    pub fn timings(&self) -> Option<[f64; 7]> {
        self.shown.as_ref().and_then(|d| d.picture.as_ref().ok()).map(|p| {
            [f64::from(p.latency_ms), f64::from(p.prepare_ms), p.paint_ms, f64::from(p.phases[0]), f64::from(p.phases[1]), f64::from(p.phases[2]), f64::from(p.phases[3])]
        })
    }
    pub fn paint_ms(&self) -> Option<f64> {
        self.shown
            .as_ref()
            .and_then(|d| d.picture.as_ref().ok())
            .map(|p| p.paint_ms)
    }
    /// Screenshot/test seam. Never map or poll this texture on an interface thread.
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.shown
            .as_ref()
            .and_then(|d| d.picture.as_ref().ok())
            .map(|p| p.frame.texture())
    }
    pub fn worker_exited(&self) -> bool {
        self.shared.exited.load(Ordering::Acquire)
    }
    pub fn close(&mut self) {
        if self.shared.closed.load(Ordering::Acquire) {
            return;
        }
        // The worker may own an outstanding return. A separate final slot moves
        // the displayed frame back too, keeping GPU reclamation on the worker.
        if let Some(shown) = self.shown.take() {
            drop(self.shared.shutdown_frame.replace(Some(shown)));
        }
        self.shared.closed.store(true, Ordering::Release);
        self.shared.kick();
        self.status = PaintStatus::Closed;
    }
}
impl Drop for Painter {
    fn drop(&mut self) {
        self.close();
    }
}

fn run(
    shared: Arc<Shared>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    clock: Arc<dyn Clock>,
    limits: PaintLimits,
) {
    let mut renderer: Option<Renderer> = None;
    let mut pictures = pictures::Pictures::default();
    // Finished outputs the interface handed back, reused before the renderer makes a new one (at most three exist).
    let mut spare: Vec<RenderedFrame> = Vec::new();
    let mut request: Option<Ticket> = None;
    // What the last published picture was painted from: its frame's request serial and the view's serial.
    let mut painted: Option<(u64, u64)> = None;
    let mut listening = false;
    while !shared.closed.load(Ordering::Acquire) {
        for slot in &shared.returned {
            if let Some(delivery) = slot.take()
                && let Ok(picture) = delivery.picture
            {
                spare.push(picture.frame);
            }
        }
        spare.truncate(2);
        if let Some(latest) = shared.request.take() {
            request = Some(*latest);
        }
        let Some(wanted) = request.as_ref() else {
            shared.wait();
            continue;
        };
        if !wanted.frame.alive() {
            request = None;
            continue;
        }
        // The newest frame that is complete: the one asked for, or one asked for before it that is on its way
        // there. Painting it while the newer frame is still being built is what keeps a picture on every turn.
        let frame = match wanted.frame.newest_stage() {
            Some(frame) if painted.is_none_or(|(stamp, _)| frame.stamp() >= stamp) => frame,
            _ => {
                if let Some(error) = wanted.frame.failure() {
                    publish(&shared, &mut spare, wanted.clone(), Err(PaintError::Frame(error)));
                    painted = Some((wanted.frame.stamp(), wanted.serial));
                    request = None;
                    continue;
                }
                shared.wait();
                continue;
            }
        };
        let identity = (frame.stamp(), wanted.serial);
        if painted == Some(identity) {
            if frame.stamp() >= wanted.frame.stamp() {
                request = None;
            } else {
                shared.wait();
            }
            continue;
        }
        let ticket = Ticket {
            key: PaintKey { prepared: frame.key().clone(), view: wanted.key.view.clone() },
            frame,
            serial: wanted.serial,
        };
        let ticket = &ticket;
        let ready = match ticket.read() {
            Ok(Some(ready)) => ready,
            Ok(None) => {
                shared.wait();
                continue;
            }
            Err(error) => {
                publish(&shared, &mut spare, ticket.clone(), Err(PaintError::Frame(error)));
                painted = Some(identity);
                continue;
            }
        };
        // Decoders wake this worker when pictures it waits for are ready, instead of it asking on a timer.
        if !listening && let Some(engine) = &ready.pictures {
            listening = true;
            let worker = Arc::downgrade(&shared);
            engine.listen_pictures(Some(Arc::new(move || {
                if let Some(shared) = worker.upgrade() {
                    shared.kick();
                }
            })));
        }
        let start = clock.now();
        let active = renderer.get_or_insert_with(|| {
            let renderer = take_warm(&device, format).unwrap_or_else(|| make_renderer(&device, &queue, format));
            // The constructor stages its initial picture table. A refusal
            // before picture preparation must flush that real write once too.
            pictures.queued_bytes = renderer.picture_upload_bound();
            renderer
        });
        if let Some(output) = spare.pop() {
            active.recycle_frame(output);
        }
        let mut phases = [0.0f32; 4];
        let mut matrix = [0.0f64; 6];
        let mut gpu = None;
        let mut result = paint(
            active,
            &mut pictures,
            &ready,
            ticket,
            limits,
            &shared,
            clock.as_ref(),
            &mut phases,
            &mut matrix,
        )
        .map(|(frame, done)| {
            gpu = Some(done);
            Picture {
                ticket: ticket.clone(),
                frame,
                paint_ms: clock.now().saturating_sub(start).as_secs_f64() * 1000.0,
                prepare_ms: ready.frame.ms,
                latency_ms: ready.latency.as_secs_f32() * 1000.0,
                handles: ready.handles.clone(),
                camera: ready.frame.camera,
                matrix,
                phases,
            }
        });
        // Retire cancelled/refused owners promptly, including under a GPU stall.
        // Drain the single admitted batch before creating another renderer; a
        // cancellation must not turn the next request into another upload slot.
        if result.is_err() {
            submit_uploads(active, &mut pictures, &shared);
            drop(renderer.take());
            // Outputs belong to the renderer that made them.
            spare.clear();
            pictures = pictures::Pictures::default();
            #[cfg(test)]
            shared.probe.retired();
            if let Err(error) = finish_gpu(&device, &queue, &shared, None) {
                result = Err(error);
            }
        }
        if ticket.current() && !shared.closed.load(Ordering::Acquire) {
            publish(&shared, &mut spare, ticket.clone(), result);
            painted = Some(identity);
        } else if let Ok(picture) = result {
            spare.push(picture.frame);
        }
        // The picture is on its way to the screen. Nothing else is painted until the GPU has finished it, so this
        // worker never has more than one picture queued on the GPU; a close or a new revision ends the wait.
        if let Some(done) = gpu {
            if await_gpu(&device, &shared, &done, Some(ticket)).is_err() {
                drop(renderer.take());
                spare.clear();
                pictures = pictures::Pictures::default();
                #[cfg(test)]
                shared.probe.retired();
                let _ = finish_gpu(&device, &queue, &shared, None);
            } else {
                pictures.queued_bytes = 0;
                pictures.submitted = false;
            }
        }
    }
    // Every close/error/drop path frees the pictures, CPU list and device handles
    // here. There is no join and no destructor of these payloads on the UI path.
    drop(request);
    drop(spare);
    drop(shared.request.take());
    drop(shared.ready.take());
    for slot in &shared.returned {
        drop(slot.take());
    }
    drop(shared.shutdown_frame.take());
    drop(renderer);
    drop(pictures);
    #[cfg(test)]
    shared.probe.retired();
    drop(queue);
    drop(device);
    shared.exited.store(true, Ordering::Release);
    (shared.wake)();
}

/// Publishes a finished picture. One the interface has not taken yet is replaced, and its output comes back here.
fn publish(shared: &Shared, spare: &mut Vec<RenderedFrame>, ticket: Ticket, picture: Result<Picture, PaintError>) {
    let old = shared.ready.replace(Some(Box::new(Delivery {
        ticket: Some(ticket),
        picture,
    })));
    if let Some(old) = old
        && let Ok(picture) = old.picture
    {
        spare.push(picture.frame);
    }
    (shared.wake)();
}

/// How a stage frame is seen at its presentation: the view (the canvas through the camera, zoomed, panned, turned) and the
/// turn alone, which a renderer applies to what is drawn in screen space. The GPU painter and the CPU picture use it alike.
pub(super) fn frame_view(input: &super::Presentation, ready: &WorkerFrame) -> (ViewParams, Option<[f64; 6]>) {
    let scene = &ready.key.inputs.scene;
    let doc = &ready.generation.prepared.doc;
    let camera = ready.frame.camera.as_ref().filter(|_| scene.camera);
    let upright = styk_eval::view::camera_matrix(doc, camera, input.zoom, input.pan);
    let orient = styk_eval::view::orientation(
        input.rotation,
        input.flip,
        [
            input.pan[0] + doc.canvas[0] as f64 * input.zoom / 2.0,
            input.pan[1] + doc.canvas[1] as f64 * input.zoom / 2.0,
        ],
    );
    let view = ViewParams {
        matrix: orient.map_or(upright, |o| styk_eval::view::compose(o, upright)),
        artboard: [
            input.pan[0],
            input.pan[1],
            input.pan[0] + doc.canvas[0] as f64 * input.zoom,
            input.pan[1] + doc.canvas[1] as f64 * input.zoom,
        ],
        clip_to_artboard: scene.clip_to_canvas,
        clear: [0.0; 4],
        zoom: input.zoom,
        pan: input.pan,
        stretch: 1.0,
        camera_view: camera.is_some(),
        camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
    };
    (view, orient)
}

fn paint(
    renderer: &mut Renderer,
    pictures: &mut pictures::Pictures,
    ready: &WorkerFrame,
    ticket: &Ticket,
    limits: PaintLimits,
    shared: &Arc<Shared>,
    clock: &dyn Clock,
    phases: &mut [f32; 4],
    matrix: &mut [f64; 6],
) -> Result<(RenderedFrame, Arc<AtomicBool>), PaintError> {
    let mut lap = { let mut at = clock.now(); move |phase: &mut f32| { let now = clock.now(); *phase = now.saturating_sub(at).as_secs_f32() * 1000.0; at = now; } };
    #[cfg(feature = "devtools")]
    let _trace = styk_trace::span!("stage.paint");
    let input = &ticket.key.view;
    let bytes = u64::from(input.size[0]) * u64::from(input.size[1]) * 4;
    let required = bytes.saturating_mul(3);
    if required > limits.output_bytes {
        return Err(PaintError::Budget {
            required,
            limit: limits.output_bytes,
        });
    }
    if input
        .size
        .iter()
        .any(|&x| x > renderer.device().limits().max_texture_dimension_2d)
    {
        return Err(PaintError::Device(
            "stage size exceeds the device texture limit".into(),
        ));
    }
    let (view, orient) = frame_view(input, ready);
    *matrix = view.matrix;
    renderer.set_orientation(orient);
    renderer.set_multisampled(input.samples == 4);
    let plan = renderer.plan_frame(&ready.frame.list, &view, input.size);
    lap(&mut phases[0]);
    let required = renderer.working_set_bound(&plan);
    if required > limits.working_bytes {
        return Err(PaintError::Budget {
            required,
            limit: limits.working_bytes,
        });
    }
    pictures.begin();
    loop {
        if !ticket.current() || shared.closed.load(Ordering::Acquire) {
            return Err(PaintError::Closed);
        }
        let complete = pictures.prepare(
            renderer,
            &ready.generation,
            ready.pictures.as_ref(),
            &ready.frame.list,
            PaintLimits {
                working_bytes: limits.working_bytes - required,
                ..limits
            },
        )?;
        // Bound upload staging while decodes run on the engine's workers. The
        // admitted rendering plan stays owned here throughout resource readiness.
        if submit_uploads(renderer, pictures, shared) {
            finish_gpu(renderer.device(), renderer.queue(), shared, Some(ticket))?;
            pictures.queued_bytes = 0;
            pictures.submitted = false;
        }
        if complete { break; }
        shared.wait();
    }
    lap(&mut phases[1]);
    if !ticket.current() || shared.closed.load(Ordering::Acquire) {
        return Err(PaintError::Closed);
    }
    renderer.set_list(&ready.frame.list);
    let mut encoder = renderer
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("styk stage"),
        });
    renderer.render_planned(&mut encoder, plan);
    renderer.queue().submit([encoder.finish()]);
    #[cfg(test)]
    shared.probe.draw_submitted();
    lap(&mut phases[2]);
    // One cached successor, in the scheduler's playback order. Decode workers
    // already run independently. Use only the time this submitted frame needs;
    // speculation must not delay its publication waiting for a future decode.
    if let Some(next_ticket) = ticket.frame.next_playback()
        && let Ok(Some(next)) = next_ticket.read()
    {
        pictures.begin();
        if ticket.current() && next_ticket.current() && !shared.closed.load(Ordering::Acquire) {
            // One upload slice only. Its bytes are admitted by Pictures against
            // the remaining working budget before write_texture. Atlas growth
            // can add one copy submission; no further slice starts until both
            // complete. Missing decode output never creates an empty submission.
            match pictures.prefetch(renderer,&next.generation,next.pictures.as_ref(),&ready.frame.list,&next.frame.list,
                PaintLimits { working_bytes:limits.working_bytes-required,..limits }) {
                Ok(_) | Err(PaintError::Budget { .. } | PaintError::Decode) => {},
                Err(error) => return Err(error),
            }
            // Refusal belongs to the future frame; already staged work is drained.
            submit_uploads(renderer, pictures, shared);
        }
    }
    // Published at its submission: the interface draws it on the same queue, so the GPU orders that after this
    // work. The worker waits for the GPU after publishing (`run`), before it paints anything else.
    let done = signal(renderer.queue(), shared);
    lap(&mut phases[3]);
    let frame = renderer.take_frame().ok_or_else(|| PaintError::Device("renderer produced no frame".into()))?;
    Ok((frame, done))
}

fn submit_uploads(renderer: &Renderer, pictures: &mut pictures::Pictures, shared: &Shared) -> bool {
    if pictures.queued_bytes == 0 || pictures.submitted { return false; }
    #[cfg(test)]
    shared.probe.upload_submitted(pictures.queued_bytes);
    #[cfg(not(test))]
    let _ = shared;
    renderer.queue().submit([]);
    pictures.submitted = true;
    true
}

fn finish_gpu(device: &wgpu::Device, queue: &wgpu::Queue, shared: &Arc<Shared>, ticket: Option<&Ticket>) -> Result<(), PaintError> {
    let completed = signal(queue, shared);
    await_gpu(device, shared, &completed, ticket)
}

/// A flag the GPU sets once the work submitted so far is done (it also wakes the worker).
fn signal(queue: &wgpu::Queue, shared: &Arc<Shared>) -> Arc<AtomicBool> {
    let completed = Arc::new(AtomicBool::new(false));
    let done = completed.clone();
    let wake = Arc::downgrade(shared);
    queue.on_submitted_work_done(move || {
        if let Some(shared) = wake.upgrade() {
            #[cfg(test)]
            if shared.probe.hold_completion(done.clone()) { return; }
            done.store(true, Ordering::Release);
            shared.kick();
            return;
        }
        done.store(true, Ordering::Release);
    });
    completed
}

/// Waits for `completed`, servicing the device. Ends early, with `Closed`, when the painter closes or the ticket's
/// revision is gone.
fn await_gpu(device: &wgpu::Device, shared: &Arc<Shared>, completed: &AtomicBool, ticket: Option<&Ticket>) -> Result<(), PaintError> {
    // Only this worker services GPU completion. No blocking poll (a wait inside the device would hold its lock
    // against the interface's own submissions), no growing submission queue, no partial or deadline publication.
    // The poll is cheap, so it is asked often: a picture is published within a fraction of a millisecond of the GPU
    // finishing it, not at the next tick of a slow timer.
    while !completed.load(Ordering::Acquire) {
        if shared.closed.load(Ordering::Acquire) || ticket.is_some_and(|ticket| !ticket.current()) {
            return Err(PaintError::Closed);
        }
        device.poll(wgpu::PollType::Poll)
            .map_err(|e| PaintError::Device(e.to_string()))?;
        if !completed.load(Ordering::Acquire) {
            shared.wait_for(Duration::from_micros(300));
        }
    }
    Ok(())
}
