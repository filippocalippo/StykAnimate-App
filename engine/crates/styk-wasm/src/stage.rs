//! One canvas: the GPU surface and the renderer that draws prepared frames into it.

use std::sync::Arc;

use styk_engine::edit::{EditOptions, EditScene, Onion};
use styk_engine::{Engine, Generation, Uploaded};
use styk_render::{Renderer, ViewParams, wgpu};
use wasm_bindgen::prelude::*;

mod pictures;
pub(crate) use pictures::ViewPictures;

use crate::engine::EngineHandle;
use crate::js_error;

/// Pixels of decoded images uploaded per frame at most, so a document with many
/// sprites fills its atlas over a few frames instead of stalling one.
const IMAGE_UPLOAD_BYTES: usize = 8 << 20;

/// Stale slots of the levels beside the ones on show written in each idle slice (about a megabyte of texels).
const LIVE_WARM_SLOTS: usize = 64;

/// The live drawing levels written before a frame has shown which it needs: the cel's own
/// pixels and the level above (a view that fits the artboard on screen).
const FIRST_LEVELS: styk_eval::live::Levels = 0b11;

/// Device errors kept for the interface between two reads; later ones are dropped.
const MAX_REPORTED_ERRORS: usize = 8;

/// Whether the stage keeps each frame to draw the next in a part of it (`Renderer::set_keep_frames`, docs/engine/rendering.md
/// "A frame drawn in a part of the one before it"): only on a software rasterizer, which shades every pixel it is given. A graphics
/// card draws every frame whole: keeping one stores its multisampled samples after the resolve and loads them in the next frame,
/// which every redraw of an unchanged frame did (a hover, a selection), and which costs an integrated GPU's memory bandwidth on every
/// frame. The editor that drew with the graphics card before 1.3.0 never carried samples from one frame to the next.
fn keeps_frames(device: &wgpu::Device) -> bool {
    device.adapter_info().device_type == wgpu::DeviceType::Cpu
}

/// [`Stage::pictures_pending`]: the last frame drawn has all its pictures (or none it
/// lacks can still come), lacks some that are decoded and wait for upload (draw again
/// on the next frame), or lacks some still being decoded (draw again once the engine's
/// progress counter advances).
const PICTURES_COMPLETE: u32 = 0;
const PICTURES_DECODED: u32 = 1;
const PICTURES_DECODING: u32 = 2;

/// What the stage drew last: the camera monitor shows the same frame (`views.rs`).
#[derive(Clone, Default)]
pub(crate) enum Shown {
    #[default]
    Nothing,
    Edit { generation: u64, edits: u64, effects: bool, scene: std::sync::Arc<EditScene>, hidden: Vec<u32>, translations: Vec<(u32, [f64; 2])> },
    Prepared { generation: u64, tick: f64, epoch: u64 },
}

/// One onion skin as the stage draws it: the pose it is kept as (`EditScene::update_ghost`) and what is not drawn of it.
struct Skin {
    id: u32,
    opacity: f64,
    tint: Option<[u8; 3]>,
    show_on_top: bool,
    hidden: Vec<u32>,
}

/// The GPU resources of a stage (absent on a CPU-only fallback stage where neither WebGPU nor WebGL2 is available).
pub(crate) struct GpuStage {
    pub(crate) instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    pub(crate) config: wgpu::SurfaceConfiguration,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) renderer: Renderer,
}

#[wasm_bindgen]
pub struct Stage {
    pub(crate) engine: Engine,
    /// The device presents through WebGPU (a second canvas can share it), not WebGL2 or CPU.
    pub(crate) is_webgpu: bool,
    /// Present for WebGPU / WebGL2 stages; `None` for CPU-only fallback stages (`Stage::create_cpu`).
    pub(crate) gpu: Option<GpuStage>,
    /// Stage output size in device pixels.
    size: [u32; 2],
    backend: String,
    /// The document lineage and page count the sprite atlas is allocated for.
    pub(crate) atlas_of: Option<(u64, u32)>,
    /// Counts the sprite textures allocated, so the views sharing the stage's follow a new one.
    pub(crate) atlas_serial: u32,
    /// Drawing cels the interface holds live, drawn in place of their published tiles
    /// (`styk_eval::live`), and the atlas pages after the document's own allocated for their slots.
    /// Their slots are written for the levels a frame shows ([`Stage::show_live_levels`]).
    pub(crate) live: styk_eval::live::LiveCels,
    live_pages: u32,
    /// The levels the last frame that drew live tiles showed ([`Stage::warm_live`] writes the ones beside them while idle).
    live_shown: styk_eval::live::Levels,
    /// The atlas places uploaded so far, and whether the last frame drawn lacked a
    /// picture ([`Stage::pictures_pending`]).
    uploaded: Uploaded,
    /// The live slots written since the frame on show was drawn: where the next edit frame differs from it ([`Stage::draw`]).
    live_writes: styk_engine::LiveWrites,
    /// Where the drawing tiles of the list drawn last lie.
    drawing_runs: styk_engine::DrawingRuns,
    /// Edit frames drawn in a part of the frame before them (`styk_render::Renderer::redraw_within`).
    part_frames: u64,
    /// The pages of the sprite layout in the sprite texture, for a document with more of them than it keeps
    /// ([`styk_engine::Residency`]); none for a document whose texture is the layout's size.
    residency: Option<styk_engine::Residency>,
    /// The pictures asked of the engine for that document (`pictures.rs`).
    loading: pictures::Loading,
    /// The layout pages the frame on show draws.
    shown_pages: Vec<u32>,
    /// Milliseconds the last frame spent uploading pictures, and deciding whether its pictures are in.
    sync_ms: f64,
    ready_ms: f64,
    /// Frames drawn with the soft copy of some picture (a document whose pages are kept a few at a time).
    soft_frames: u64,
    /// A picture being uploaded a few rows a frame, and the rows done.
    partial: Option<(Arc<styk_engine::DecodedImage>, u32)>,
    pictures: u32,
    /// Bytes of pictures the last frame uploaded to the atlas.
    upload_bytes: usize,
    /// The effect clips whose generated effects a limit reduced in the frame on show (`DrawList::reduced_effects`), and how
    /// many times that set changed: the interface reads the set when the count moves (`Stage::reduced_effects`).
    reduced_effects: Vec<Arc<str>>,
    reduced_revision: u32,
    pub(crate) edit: EditScene,
    /// What a click on artwork draws with ([`Stage::pick_artwork`]).
    picker: styk_export::pick::Picker,
    /// What a pick of the frame on show needs, being worked out on a worker ([`Stage::prepare_pick`]): the frame, and where the worker puts it.
    pick_prep: Option<(Arc<styk_eval::eval::Frame>, Arc<std::sync::Mutex<Option<styk_export::pick::PickFrame>>>)>,
    /// The onion skins drawn behind the frame ([`Stage::set_onions`]): the set the session planned and how each is drawn.
    skins: Option<(Arc<styk_edit::OnionSet>, Vec<Skin>)>,
    /// The last frame drawn named chunks of blocks: while none on show does, the frame at rest lets go of those the renderer keeps.
    drew_blocks: bool,
    /// Effects are drawn (the editor's effects preview is on).
    pub(crate) effects: bool,
    /// The workspace view's rotation (radians) and mirroring, applied to every frame drawn
    /// ([`Stage::set_view_orientation`]).
    rotation: f64,
    flip: bool,
    /// Edit and ghost poses received, so a camera monitor list knows when it is stale.
    pub(crate) edits: u64,
    pub(crate) shown: Shown,
    /// Why the device was lost, once it is (polled by the interface: `Stage::device_lost`).
    lost: Arc<std::sync::OnceLock<String>>,
    /// Errors the device reported that nobody captured, until the interface takes them.
    errors: Arc<std::sync::Mutex<Vec<String>>>,
    /// The last frame drawn nothing because the surface had no texture to give (lost or resizing).
    surface_missed: bool,
    /// The camera monitor and frame thumbnails, drawn on this device (`views.rs`).
    pub(crate) views: crate::views::Views,
    /// Frames drawn by the processor renderer on the engine's workers instead of this device ([`Stage::set_processor`]).
    processor: Option<styk_engine::stage_raster::StageRaster>,
    /// The atlas layer of the live cels' first page the processor frames hold their slots at.
    processor_live_base: Option<u32>,
    /// Primitives and isolation groups of the last list the processor was asked to draw (its stats).
    processor_list: (usize, usize),
    /// Edit frames are drawn on the destination pixel grid ([`Stage::set_canvas_drawing`]).
    canvas_drawing: bool,
}

#[wasm_bindgen]
impl Stage {
    /// Actual successful shown head only: kind, generation, exact sample or edit
    /// stamp, prepared cache epoch, and edit-effects flag. The host derives its
    /// shown token alongside view/resource/input lifetime epochs; no scene walk.
    pub fn shown_identity(&self) -> Vec<f64> {
        match &self.shown {
            Shown::Nothing => vec![0.0; 5],
            Shown::Prepared { generation, tick, epoch } => vec![1.0, *generation as f64, *tick, *epoch as f64, 0.0],
            Shown::Edit { generation, edits, effects, .. } => vec![2.0, *generation as f64, *edits as f64, 0.0, if *effects { 1.0 } else { 0.0 }],
        }
    }

    /// Creates the surface of `canvas`: WebGPU where the browser has it, WebGL2 otherwise.
    pub async fn create(canvas: web_sys::HtmlCanvasElement, engine: &EngineHandle) -> Result<Stage, JsError> {
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
        let (instance, surface, adapter) = crate::gpu::surface_and_adapter(wgpu::SurfaceTarget::Canvas(canvas)).await.map_err(js_error)?;
        Stage::from_gpu(width, height, instance, surface, adapter, engine).await
    }

    /// Creates a WebGL2 surface over `canvas` directly (used on retry when WebGPU fails to start a device).
    pub async fn create_webgl(canvas: web_sys::HtmlCanvasElement, engine: &EngineHandle) -> Result<Stage, JsError> {
        let (width, height) = (canvas.width().max(1), canvas.height().max(1));
        let (instance, surface, adapter) = crate::gpu::webgl_surface_and_adapter(wgpu::SurfaceTarget::Canvas(canvas)).await.map_err(js_error)?;
        Stage::from_gpu(width, height, instance, surface, adapter, engine).await
    }

    /// Creates a CPU-only stage backed by `styk-raster` on the engine's worker threads (used when neither WebGPU nor WebGL2 can create a surface).
    pub fn create_cpu(width: u32, height: u32, engine: &EngineHandle) -> Stage {
        let (width, height) = (width.max(1), height.max(1));
        engine.engine.redecode_images();
        Stage {
            engine: engine.engine.clone(),
            is_webgpu: false,
            gpu: None,
            size: [width, height],
            backend: "CPU · styk-raster".into(),
            atlas_of: None,
            atlas_serial: 0,
            live: styk_eval::live::LiveCels::new(FIRST_LEVELS),
            live_pages: 0,
            live_shown: 0,
            uploaded: Uploaded::default(),
            live_writes: Default::default(),
            drawing_runs: Default::default(),
            part_frames: 0,
            residency: None,
            loading: Default::default(),
            shown_pages: Vec::new(),
            partial: None,
            soft_frames: 0,
            sync_ms: 0.0,
            ready_ms: 0.0,
            pictures: PICTURES_COMPLETE,
            upload_bytes: 0,
            reduced_effects: Vec::new(),
            reduced_revision: 0,
            edit: EditScene::default(),
            picker: Default::default(),
            pick_prep: None,
            drew_blocks: false,
            skins: None,
            effects: true,
            rotation: 0.0,
            flip: false,
            edits: 0,
            shown: Shown::Nothing,
            lost: Arc::new(std::sync::OnceLock::new()),
            errors: Arc::default(),
            surface_missed: false,
            views: Default::default(),
            processor: Some(styk_engine::stage_raster::StageRaster::new(&engine.engine)),
            processor_live_base: None,
            processor_list: (0, 0),
            canvas_drawing: false,
        }
    }

    async fn from_gpu(width: u32, height: u32, instance: wgpu::Instance, surface: wgpu::Surface<'static>, adapter: wgpu::Adapter, engine: &EngineHandle) -> Result<Stage, JsError> {
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("styk stage"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(js_error)?;
        let capabilities = surface.get_capabilities(&adapter);
        let format = capabilities.formats.iter().copied().find(|f| !f.is_srgb()).or(capabilities.formats.first().copied()).ok_or_else(|| js_error("the canvas has no surface format"))?;
        // The pasteboard around the document is the page showing through. Every WebGPU canvas
        // supports premultiplied alpha, but wgpu's WebGPU backend lists only opaque (which
        // presented the pasteboard black).
        let alpha_mode = if info.backend == wgpu::Backend::BrowserWebGpu || capabilities.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else {
            capabilities.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto)
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        let lost = Arc::new(std::sync::OnceLock::new());
        let reason = lost.clone();
        device.set_device_lost_callback(move |why, message| {
            let _ = reason.set(format!("{why:?}: {message}"));
        });
        // An error nobody captures would otherwise panic and stop the whole engine module: it is
        // kept for the interface to report, and running out of memory ends the device.
        let errors: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let (reported, exhausted) = (errors.clone(), lost.clone());
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            if matches!(error, wgpu::Error::OutOfMemory { .. }) {
                let _ = exhausted.set(format!("out of memory: {error}"));
            }
            let mut kept = reported.lock().unwrap_or_else(|e| e.into_inner());
            if kept.len() < MAX_REPORTED_ERRORS {
                kept.push(error.to_string());
            }
        }));
        let mut renderer = Renderer::new(&device, &queue, format);
        // Effect images between passes in half floats wherever the device renders to and filters them (on WebGL2: with
        // `EXT_color_buffer_float`), as on WebGPU; else eight bits, dithered.
        renderer.set_float_effects(styk_render::effects::executor::float_supported(&adapter));
        // A stroke changes a part of the frame: on a software rasterizer the stage keeps each frame, so the next is drawn again in
        // that part alone (`keeps_frames`).
        renderer.set_keep_frames(keeps_frames(&device));
        // Generated effects' shading compiles now, with the app's start, not on the first frame that draws one.
        renderer.prepare_effects();
        // A stage over a document that is already open (the canvas was replaced after a lost device):
        // the pictures decoded so far went to the stage before it.
        engine.engine.redecode_images();
        let is_webgpu = info.backend == wgpu::Backend::BrowserWebGpu;
        Ok(Stage {
            engine: engine.engine.clone(),
            is_webgpu,
            gpu: Some(GpuStage { instance, surface, config, device, queue, renderer }),
            size: [width, height],
            backend: format!("{:?} · {}", info.backend, info.name),
            atlas_of: None,
            atlas_serial: 0,
            live: styk_eval::live::LiveCels::new(FIRST_LEVELS),
            live_pages: 0,
            live_shown: 0,
            uploaded: Uploaded::default(),
            live_writes: Default::default(),
            drawing_runs: Default::default(),
            part_frames: 0,
            residency: None,
            loading: Default::default(),
            shown_pages: Vec::new(),
            partial: None,
            soft_frames: 0,
            sync_ms: 0.0,
            ready_ms: 0.0,
            pictures: PICTURES_COMPLETE,
            upload_bytes: 0,
            reduced_effects: Vec::new(),
            reduced_revision: 0,
            edit: EditScene::default(),
            picker: Default::default(),
            pick_prep: None,
            skins: None,
            drew_blocks: false,
            effects: true,
            rotation: 0.0,
            flip: false,
            edits: 0,
            shown: Shown::Nothing,
            lost,
            errors,
            surface_missed: false,
            views: Default::default(),
            processor: None,
            processor_live_base: None,
            processor_list: (0, 0),
            canvas_drawing: false,
        })
    }

    /// Draws frames with the processor renderer on the engine's workers (`true`) instead of this device: the page shows
    /// them from [`Stage::processor_frame`].
    /// Every frame drawn goes through [`Stage::draw`] as before (its pictures, live cels and orientation included); only the
    /// drawing itself moves (`styk_engine::stage_raster`). Switching it off lets go of its frames and pictures on a worker.
    pub fn set_processor(&mut self, on: bool) {
        let on = on || self.gpu.is_none();
        if on != self.processor.is_some() {
            self.processor = on.then(|| styk_engine::stage_raster::StageRaster::new(&self.engine));
            // The processor's pictures start empty: the live cels' slots are written to it again with the next frame.
            self.processor_live_base = None;
            // The device keeps no frame to draw a stroke's part over while it draws nothing (its next frame is drawn whole).
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.renderer.set_keep_frames(!on && keeps_frames(&gpu.device));
            }
            self.live_writes.clear();
        }
    }

    /// Whether frames are drawn on the engine's workers.
    pub fn processor(&self) -> bool {
        self.processor.is_some()
    }

    /// The newest frame the workers finished and the page has not shown: `[address, width, height, serial]` of its
    /// straight RGBA rows in the engine's memory, valid until the next call into the stage; empty when there is none.
    pub fn processor_frame(&mut self) -> Vec<f64> {
        let Some(processor) = self.processor.as_mut() else { return Vec::new() };
        processor.poll();
        match processor.ready() {
            Some(shot) => vec![shot.pixels().as_ptr() as usize as f64, shot.width as f64, shot.height as f64, shot.serial as f64],
            None => Vec::new(),
        }
    }

    /// The number of the last frame asked of the workers (each draw that returned true asks for one).
    pub fn processor_serial(&self) -> f64 {
        self.processor.as_ref().map_or(0.0, |processor| processor.serial() as f64)
    }

    /// Whether a frame is still being drawn on the workers.
    pub fn processor_pending(&mut self) -> bool {
        self.processor.as_mut().is_some_and(|processor| processor.poll())
    }

    /// Whether the processor could not draw a frame (a picture it samples could not be held in memory): the page draws
    /// with the graphics device from then on.
    pub fn processor_failed(&self) -> bool {
        self.processor.as_ref().is_some_and(|processor| processor.failed())
    }

    /// The page copied frame `serial` ([`Stage::processor_frame`]).
    pub fn processor_shown(&mut self, serial: f64) {
        if let Some(processor) = self.processor.as_mut() {
            processor.shown(serial as u64);
        }
    }

    /// Why the graphics device was lost (the browser reset it, the driver stopped), or an empty
    /// string while it is not. A lost stage draws nothing more: the page makes a new one.
    pub fn device_lost(&self) -> String {
        self.lost.get().cloned().unwrap_or_default()
    }

    /// The errors the device reported that nothing captured since the last call (validation
    /// errors, out of memory), newline-separated: empty when there are none.
    pub fn take_device_errors(&self) -> String {
        std::mem::take(&mut *self.errors.lock().unwrap_or_else(|e| e.into_inner())).join("\n")
    }

    /// Destroys the graphics device as a driver reset would: the stage then reports it lost
    /// ([`Stage::device_lost`]). For tests of the interface's recovery.
    pub fn lose_device(&self) {
        if let Some(gpu) = &self.gpu {
            gpu.device.destroy();
        }
    }

    /// Whether the last frame drew nothing because the surface had no texture to give (it was lost
    /// or being resized and is configured again): asking again on the next animation frame works.
    pub fn surface_pending(&self) -> bool {
        self.surface_missed
    }

    /// Turns effects on or off (the editor's effects preview).
    pub fn set_effects(&mut self, on: bool) {
        self.effects = on;
    }

    /// Rotates the workspace view by `rotation` radians about the artboard's centre and mirrors it
    /// horizontally when `flip` (the Draw view): every frame drawn from now on, edited or prepared.
    pub fn set_view_orientation(&mut self, rotation: f64, flip: bool) {
        self.rotation = if rotation.is_finite() { rotation } else { 0.0 };
        self.flip = flip;
    }

    /// Lowers (`false`) or restores (`true`) the multisampling of the stage's edges: the preview's
    /// quality ladder under load.
    pub fn set_multisampled(&mut self, on: bool) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.set_multisampled(on);
        }
    }

    /// Whether runs of primitives draw with the simpler fragment shaders that hold their kinds (`Renderer::set_shading_runs`:
    /// on where the device is a software rasterizer, which then draws a frame several times faster). The pixels are the
    /// same either way; the developer tools switch it to compare (`stage.shadingRuns`).
    pub fn set_shading_runs(&mut self, on: bool) {
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.set_shading_runs(on);
        }
    }

    /// Whether this stage's device chose the simpler fragment shaders: it is a software rasterizer.
    pub fn shading_runs(&self) -> bool {
        self.gpu.as_ref().map_or(true, |gpu| gpu.renderer.shading_runs())
    }

    /// The largest texture side the device allows: the surface cannot be larger.
    pub fn max_texture(&self) -> u32 {
        self.gpu.as_ref().map_or(8192, |gpu| gpu.device.limits().max_texture_dimension_2d)
    }

    /// The selected browser presenter uses direct Canvas drawing semantics.
    /// Prepared playback explicitly restores the portable world-grid policy.
    pub fn set_canvas_drawing(&mut self, direct: bool) {
        self.canvas_drawing = direct;
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.set_drawing_grid(if direct { styk_render::DrawingGrid::Destination } else { styk_render::DrawingGrid::World });
        }
    }

    /// The graphics backend and adapter in use, for the status line and reports.
    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    /// Sets the drawing buffer size in device pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        // A surface larger than the device's textures cannot be configured.
        let limit = self.max_texture();
        let (width, height) = (width.clamp(1, limit), height.clamp(1, limit));
        self.size = [width, height];
        if let Some(gpu) = self.gpu.as_mut() {
            if (width, height) != (gpu.config.width, gpu.config.height) {
                gpu.config.width = width;
                gpu.config.height = height;
                gpu.surface.configure(&gpu.device, &gpu.config);
            }
        }
    }

    /// Draws `tick`. `zoom` is device pixels per scene unit and `pan` the device-pixel
    /// position of the scene's origin; with `camera`, the scene's own camera applies on
    /// top (playback), otherwise the view is the editor's neutral one. With `wait`, a
    /// frame no worker has prepared is prepared here; otherwise nothing is drawn and
    /// `false` is returned.
    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, tick: u32, zoom: f64, pan_x: f64, pan_y: f64, camera: bool, clip_to_artboard: bool, wait: bool) -> Result<bool, JsError> {
        let snapshot = if wait { self.engine.prepared_frame_now_at(tick as f64) } else { self.engine.prepared_frame(tick as f64, None) };
        let Some(snapshot) = snapshot else { return Ok(false) };
        self.present_prepared(&snapshot, zoom, [pan_x, pan_y], camera, clip_to_artboard)
    }

    /// Presents an already prepared finite sample. A cold sample returns false and
    /// preserves the actual shown frame; evaluation always runs on the worker.
    pub fn render_sample(&mut self, tick: f64, zoom: f64, pan_x: f64, pan_y: f64, camera: bool, clip_to_artboard: bool) -> Result<bool, JsError> {
        let Some(snapshot) = self.engine.prepared_frame(tick, None) else { return Ok(false) };
        self.present_prepared(&snapshot, zoom, [pan_x, pan_y], camera, clip_to_artboard)
    }

    /// An external packet must match native readiness at the drawing boundary,
    /// even when a worker publishes between a JavaScript readiness read and draw.
    #[allow(clippy::too_many_arguments)]
    pub fn render_ticket(&mut self, generation: f64, epoch: f64, tick: f64, zoom: f64, pan_x: f64, pan_y: f64, camera: bool, clip_to_artboard: bool) -> Result<bool, JsError> {
        let (Some(generation), Some(epoch)) = (crate::engine::counter(generation), crate::engine::counter(epoch)) else { return Ok(false); };
        let Some(snapshot) = self.engine.prepared_frame(tick, Some((generation, epoch))) else { return Ok(false) };
        self.present_prepared(&snapshot, zoom, [pan_x, pan_y], camera, clip_to_artboard)
    }

    fn present_prepared(&mut self, snapshot: &styk_engine::FrameSnapshot, zoom: f64, pan: [f64; 2], camera: bool, clip_to_artboard: bool) -> Result<bool, JsError> {
        let generation = &snapshot.generation;
        let frame = &snapshot.frame;
        let drawn = self.draw(generation, &frame.list, if camera { frame.camera } else { None }, zoom, pan, clip_to_artboard, None)?;
        if drawn {
            self.shown = Shown::Prepared { generation: generation.id, tick: frame.tick, epoch: snapshot.epoch };
            self.pictures_ahead(frame.tick);
        }
        Ok(drawn)
    }

    /// Replaces the frame the editor is showing: keyframe-shaped JSON whose `objects`
    /// are poses, or `null` for an object unchanged since the last call.
    pub fn edit_frame(&mut self, json: &str) -> Result<(), JsError> {
        let generation = self.engine.generation().ok_or_else(|| js_error("no document is open"))?;
        self.edits += 1;
        self.edit.update(&generation, json.as_bytes()).map_err(js_error)
    }

    /// Replaces the frame the editor is showing with the one `session` shows at `view` (the call's view): the
    /// gesture in progress, else the document at the playhead; with `motion`, the motion-path edit's display where
    /// it shows one. No pose crosses from the interface: the frame is the session's, typed and built. `false` when the
    /// engine's document is not the session's yet (its publication has not landed): the frame is asked for again.
    pub fn edit_session(&mut self, session: &mut crate::edit::EditSession, view: &str, motion: bool) -> Result<bool, JsError> {
        // The session publishes what its reads converted (`EditSession::show`), so the generation is read after it.
        let shown = session.show(view, motion)?;
        let generation = self.engine.generation().ok_or_else(|| js_error("no document is open"))?;
        if !self.edit.update_shown(&generation, &shown) {
            return Ok(false);
        }
        self.edits += 1;
        Ok(true)
    }

    /// Sets the onion skins drawn behind the frame: the ones `session` plans for `request` (the settings, JSON) at `view` (the
    /// call's view), from its document. Poses already kept are not made again, and a set already held is not described again.
    pub fn set_onions(&mut self, session: &mut crate::edit::EditSession, view: &str, request: &str) -> Result<(), JsError> {
        let generation = self.engine.generation().ok_or_else(|| js_error("no document is open"))?;
        let set = session.onions(view, request)?;
        let held = self.skins.as_ref().is_some_and(|(held, _)| Arc::ptr_eq(held, &set));
        let mut skins = Vec::with_capacity(if held { 0 } else { set.ghosts.len() });
        let mut changed = !held;
        for ghost in &set.ghosts {
            // A pose is kept by the tick it samples (a whole number).
            let id = ghost.tick as u32;
            if !self.edit.has_ghost(id, &ghost.record) {
                self.edit.update_ghost(&generation, id, &ghost.record).map_err(js_error)?;
                changed = true;
            }
            if !held {
                skins.push(Skin { id, opacity: ghost.opacity, tint: ghost.tint, show_on_top: ghost.show_on_top, hidden: ghost.hidden.clone() });
            }
        }
        if !held {
            self.skins = Some((set, skins));
        }
        if changed {
            self.edits += 1;
        }
        Ok(())
    }

    /// Draws no onion skins.
    pub fn clear_onions(&mut self) {
        if self.skins.take().is_some() {
            self.edits += 1;
        }
    }

    /// How many times the set of effect clips reduced in the frame on show has changed: the interface reads
    /// [`Stage::reduced_effects`] when this moves.
    pub fn reduced_effects_revision(&self) -> u32 {
        self.reduced_revision
    }

    /// The identities of the effect clips whose generated effects a limit thinned or left out of the frame on show (a JSON
    /// array; docs/engine/vfx.md, "Limits"): read when [`Stage::reduced_effects_revision`] moves, not every frame.
    pub fn reduced_effects(&self) -> String {
        let ids: Vec<styk_doc::Value> = self.reduced_effects.iter().map(|id| styk_doc::Value::str(id)).collect();
        styk_doc::json::to_string(&styk_doc::Value::array(ids))
    }

    /// Whether the last edit frame's generated effects still lack some of their targets'
    /// earlier positions (they used the current pose), or it drew a filtered layer unfiltered
    /// while its effect's shaders compile (WebGL2 compiles one a frame): the interface draws again.
    pub fn refining(&self) -> bool {
        self.edit.refining() || self.gpu.as_ref().is_some_and(|gpu| gpu.renderer.effects_pending())
    }

    /// Whether the last frame drawn lacked pictures that are still to come: 0 when it had
    /// every picture it shows (or the ones it lacks will never come: a picture that failed
    /// to decode), 1 when some are decoded and wait for upload (each frame uploads a
    /// slice: draw again on the next frame), 2 when some are still being decoded on the
    /// engine's workers (draw again once the progress counter advances). Without this a
    /// still frame shown while its drawing cels decode lacked them until something else
    /// drew again.
    pub fn pictures_pending(&self) -> u32 {
        if self.edit.camera_pending().is_some() { 2 } else { self.pictures }
    }

    /// Uploads a slice of the pictures decoded since the last frame, without drawing one: the document's pictures
    /// the frame shown does not need are taken in while the interface is idle, so decoded pixels do not wait in the
    /// engine's memory (and the engine decodes the next ones). Answers like [`Stage::pictures_pending`] for the
    /// document: 0 when every picture is in, 1 when some are decoded and wait for the next slice, 2 when the
    /// rest is still being decoded.
    pub fn upload_pictures(&mut self) -> u32 {
        if self.lost.get().is_some() {
            return PICTURES_COMPLETE;
        }
        let Some(generation) = self.engine.generation() else { return PICTURES_COMPLETE };
        self.sync_images(&generation);
        let warming = self.warm_live();
        let (decoding, decoded) = self.engine.images_backlog();
        if decoded > 0 || warming { PICTURES_DECODED } else if decoding > 0 { PICTURES_DECODING } else { PICTURES_COMPLETE }
    }

    /// The picture on show is tick `tick`, which the person went to (a jump, a drag): a document whose pictures are kept a
    /// few pages at a time loads those of the ticks around it, so the next one is in when it is asked for.
    pub fn hint_tick(&mut self, tick: f64) {
        self.pictures_near(tick);
    }

    /// A cold followed pose is accepted but awaits the engine worker's shared path.
    pub fn camera_pending(&self) -> bool { self.edit.camera_pending().is_some() }

    /// The figure whose artwork is under a point of the frame on show, for a click: `request` is
    /// `{x, y, scale, hidden: [uid], locked: [uid]}` (the point in scene units, the view's scale, the figures
    /// that cannot be picked), the answer `{slot, uid}` of the topmost figure drawn there, with `part` (the segment index of
    /// the part under the point) when it is a box figure, or `null` ([`styk_export::pick`]).
    pub fn pick_artwork(&mut self, request: &str) -> Result<String, JsError> {
        let request = styk_doc::json::parse(request.as_bytes()).map_err(js_error)?;
        let number = |key: &str| request.get(key).and_then(styk_doc::Value::as_f64).ok_or_else(|| js_error(format!("a pick needs {key}")));
        let uids = |key: &str| -> std::collections::HashSet<u32> { request.get(key).and_then(styk_doc::Value::elements).map(|list| list.iter().filter_map(|uid| uid.as_f64()).map(|uid| uid as u32).collect()).unwrap_or_default() };
        let (generation, frame) = match (self.engine.generation(), self.edit.frame()) {
            (Some(generation), Some(frame)) => (generation, frame),
            _ => {
                if let Some(released) = self.picker.release() {
                    self.engine.spawn(move |_| drop(released));
                }
                return Ok("null".into());
            }
        };
        // The session's scene of the frame on show is the scene a pick builds: it is read, not built again. What the pick works out of
        // the frame (bounds, where each figure lies) is kept while the frame is on show, so a pointer moving over it costs the figures under it.
        // What a worker worked out of this frame meanwhile is taken (`Stage::prepare_pick`); the worker holds its lock only to put it down.
        let ready = self.pick_prep.as_ref().filter(|(prepared_for, _)| Arc::ptr_eq(prepared_for, &frame)).and_then(|(_, slot)| slot.try_lock().ok().and_then(|mut ready| ready.take()));
        if let Some(prepared) = ready {
            self.pick_prep = None;
            if !self.picker.holds(generation.id, &frame) && let Some(replaced) = self.picker.take(prepared) {
                self.engine.spawn(move |_| drop(replaced));
            }
        }
        let shapes = self.edit.shapes().filter(|(shown, _)| Arc::ptr_eq(shown, &frame)).map(|(_, scene)| scene);
        let hit = styk_export::pick::shown(&mut self.picker, &generation.prepared.doc, &generation.assets, generation.id, &frame, shapes.as_ref(), [number("x")?, number("y")?], request.get("scale").and_then(styk_doc::Value::as_f64).unwrap_or(1.0), &uids("hidden"), &uids("locked")).map_err(js_error)?;
        Ok(match hit {
            // Where parts overlap, all of them, nearest first: a click again on the place reaches the one behind.
            Some(hit) => match hit.part {
                Some(part) if hit.parts.len() > 1 => format!("{{\"slot\":{},\"uid\":{},\"part\":{},\"parts\":[{}]}}", hit.slot, hit.uid, part,
                    hit.parts.iter().map(usize::to_string).collect::<Vec<_>>().join(",")),
                Some(part) => format!("{{\"slot\":{},\"uid\":{},\"part\":{}}}", hit.slot, hit.uid, part),
                None => format!("{{\"slot\":{},\"uid\":{}}}", hit.slot, hit.uid),
            },
            None => "null".into(),
        })
    }

    /// What picks kept of a frame that is no longer on show (its scene is a dense frame's worth of memory) is let go of, on a worker, once
    /// another frame is drawn.
    fn release_picks(&mut self) {
        let (Some(generation), Some(frame)) = (self.engine.generation(), self.edit.frame()) else { return };
        if !self.picker.holds(generation.id, &frame) && let Some(released) = self.picker.release() {
            self.engine.spawn(move |_| drop(released));
        }
        if self.pick_prep.as_ref().is_some_and(|(prepared_for, _)| !Arc::ptr_eq(prepared_for, &frame)) && let Some(released) = self.pick_prep.take() {
            self.engine.spawn(move |_| drop(released));
        }
    }

    /// The edit frame on show stays on show (nothing else was drawn for a moment): what is kept to encode the next frame over is let go of,
    /// so that a frame at rest holds one draw list.
    pub fn rest(&mut self) {
        self.edit.rest();
        // The chunks of block layers kept on the GPU (up to 32.5 MiB) go once a frame without any stays on show: a document whose
        // block layers were deleted or hidden, or one without, after one with in the same atlas. The next frame of blocks uploads its own.
        if !self.drew_blocks && let Some(gpu) = self.gpu.as_mut() && gpu.renderer.block_memory().0 > 0 {
            gpu.renderer.release_blocks();
        }
    }

    /// Works out on an idle worker what a pick of the edit frame on show needs (its figures' bounds and where their items lie,
    /// `styk_export::pick::prepare`), so that the first pick of the frame does not work it out on the interface thread. The interface asks once
    /// a frame has stayed on show a moment (a pointer coming back to the stage after a seek); a frame the picker holds already, or one being
    /// prepared, is not prepared again.
    pub fn prepare_pick(&mut self) {
        let (Some(generation), Some((frame, scene))) = (self.engine.generation(), self.edit.shapes()) else { return };
        if self.picker.holds(generation.id, &frame) || self.pick_prep.as_ref().is_some_and(|(held, _)| Arc::ptr_eq(held, &frame)) {
            return;
        }
        let slot = Arc::new(std::sync::Mutex::new(None));
        let out = slot.clone();
        self.pick_prep = Some((frame.clone(), slot));
        self.engine.spawn_idle(move |_| {
            let prepared = styk_export::pick::prepare(&generation.prepared.doc, generation.id, &frame, &scene);
            *out.lock().unwrap_or_else(|error| error.into_inner()) = Some(prepared);
        });
    }

    /// The camera the edit frame the stage holds was authored with (the frame drawn last): `[is_default, x, y, scale, angle]`, empty when
    /// the stage holds no edit frame. What the camera outline is drawn from, without a read of the whole frame.
    pub fn edit_camera(&self) -> Vec<f64> {
        let Some(frame) = self.edit.frame() else { return Vec::new() };
        match frame.camera {
            Some(camera) => vec![if camera.is_default { 1.0 } else { 0.0 }, camera.x, camera.y, camera.scale, camera.angle],
            None => vec![1.0, 0.0, 0.0, 1.0, 0.0],
        }
    }

    /// The unique ids of the objects of the edit frame the stage holds, by slot: what the interface needs to say which figures are hidden or
    /// dragged, without a copy of the frame (the frame is the session's).
    pub fn edit_uids(&self) -> Vec<u32> {
        self.edit.frame().map(|frame| frame.objects.iter().map(|object| object.uid).collect()).unwrap_or_default()
    }

    /// Draws the edit frame with the onion skins set by [`Stage::set_onions`]. `hidden` lists object slots not drawn;
    /// `translations` holds `slot, dx, dy` triples of dragged objects; `background` is an ARGB canvas colour
    /// replacing the scene background, or a negative number for none.
    #[allow(clippy::too_many_arguments)]
    pub fn render_edit(&mut self, zoom: f64, pan_x: f64, pan_y: f64, camera: bool, clip_to_artboard: bool, hidden: &[u32], translations: &[f64], background: f64) -> Result<bool, JsError> {
        let Some(generation) = self.engine.generation() else { return Ok(false) };
        let translations: Vec<(u32, [f64; 2])> = translations.chunks_exact(3).map(|t| (t[0] as u32, [t[1], t[2]])).collect();
        let onion_list: Vec<Onion<'_>> = self
            .skins
            .iter()
            .flat_map(|(_, skins)| skins)
            .map(|skin| Onion { id: skin.id, opacity: skin.opacity, tint: skin.tint, show_on_top: skin.show_on_top, hidden: &skin.hidden })
            .collect();
        // Generated effects evaluate earlier anchors for at most 6 ms a frame, as the editor does
        // (`INTERACTIVE_SAMPLING_MS`); the rest refine over the next frames (`refining`).
        let options = EditOptions { hidden, translations: &translations, background: (background >= 0.0).then_some(background as u32), onions: &onion_list, bypass_effects: !self.effects, camera, prepare_camera: false, clock: Some(crate::clock), anchor_budget_ms: 6.0, live: (!self.live.is_empty()).then_some(&self.live) };
        let Some(list) = self.edit.draw_list(&generation, &options).map_err(js_error)? else {
            if let Some(tick) = self.edit.camera_pending()
                && !generation.prepared.doc.keyframes.is_empty()
            {
                // Both neighbours are bounded existing frame tickets. At a follow
                // clip's end ceil(tick) can be inactive; floor(tick) warms its last row.
                // Presentation still waits on travel_ready for this exact Prepared.
                let last = generation.playable_ticks().saturating_sub(1);
                let before = (tick.floor().max(0.0) as u32).min(last);
                let after = (tick.ceil().max(0.0) as u32).min(last);
                self.engine.request(before, &[after, before]);
            }
            // A definitions-only mirror has no target poses. Its adapter first
            // syncs frames asynchronously; sampling its empty projection would
            // publish a camera path for the wrong document.
            return Ok(false);
        };
        // A list encoded over the one before it: the renderer, holding that one, writes the primitives that changed, and the frame differs
        // from the one drawn last in those primitives (and the live slots written since): it is drawn again in that part where it can be.
        let changes = self.edit.take_changes();
        let before = self.gpu.as_ref().and_then(|gpu| match &changes {
            Some(changes) if gpu.renderer.holds_list(&changes.since) => Some((changes.since.clone(), changes.prims.clone())),
            None if gpu.renderer.holds_list(&list) => Some((list.clone(), Vec::new())),
            _ => None,
        });
        if let (Some(gpu), Some(changes)) = (self.gpu.as_mut(), changes) {
            gpu.renderer.note_changes(&list, &changes.since, changes.prims);
        }
        let scene_camera = if camera { self.edit.camera() } else { None };
        let drawn = self.draw(&generation, &list, scene_camera, zoom, [pan_x, pan_y], clip_to_artboard, before)?;
        if drawn {
            self.release_picks();
            self.shown = Shown::Edit { generation: generation.id, edits: self.edits, effects: self.effects, scene: std::sync::Arc::new(self.edit.snapshot()), hidden: hidden.to_vec(), translations };
        }
        Ok(drawn)
    }

    /// Lays the sprite atlas out for `generation` and uploads a slice of the pictures decoded
    /// since (the camera monitor and thumbnails sample the same atlas).
    pub(crate) fn sync_images(&mut self, generation: &Arc<Generation>) {
        self.sync_atlas(generation);
        self.uploaded.observe(&generation.assets);
        self.flush_live();
        // A frame waiting for its pictures takes every one that is decoded; otherwise a slice a frame, and a picture
        // larger than the slice goes in over several frames (a 4K picture is 64 MiB).
        let waiting = self.loading.waiting();
        // A slice a frame: smaller while a stroke is being drawn and just after (the interface thread has a frame to keep).
        let now = crate::clock();
        let slice = self.live.picture_budget(now, IMAGE_UPLOAD_BYTES);
        self.upload_bytes = 0;
        // A stroke, an undo or a move changed a live cel a moment ago: the pictures that can wait (the published copy of what the live
        // cel shows is the largest) are taken in once it has been quiet, and at once by a frame that needs them.
        if !waiting && self.live.changing(now) {
            return;
        }
        // What this call uploads is in the table the shaders read from the next frame on.
        let flush = |stage: &mut Stage| { if let Some(gpu) = stage.gpu.as_mut() { gpu.renderer.flush_pictures(); } };
        if let Some((image, done)) = self.partial.take() {
            if !self.has_place(&generation.assets, &image) {
                return;
            }
            let rows = if waiting { image.height } else { (slice / (image.width as usize * 4)).max(1) as u32 };
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.renderer.upload_rows(&generation.assets, &image, done, rows);
            }
            // The processor was given the picture whole when it was taken (below), or decodes it itself when it was switched on later.
            self.upload_bytes = rows.min(image.height - done) as usize * image.width as usize * 4;
            if done + rows < image.height {
                self.partial = Some((image, done + rows));
            } else {
                self.picture_arrived(&generation.assets, &image);
                flush(self);
            }
            return;
        }
        let images = self.engine.take_images(if waiting { usize::MAX } else { slice });
        for image in images {
            // A picture whose page left while it was decoded is dropped: it is decoded again when it is wanted.
            if !self.has_place(&generation.assets, &image) {
                continue;
            }
            // Frames drawn on the workers sample the same decoded pixels (shared, not copied).
            if let Some(processor) = self.processor.as_mut() {
                processor.add_image(&generation.assets, image.clone());
            }
            if let Some(gpu) = self.gpu.as_mut() {
                let rows = (slice / (image.width as usize * 4)).max(1) as u32;
                if waiting || image.height <= rows {
                    gpu.renderer.upload_rows(&generation.assets, &image, 0, image.height);
                    self.upload_bytes += image.rgba.len();
                    self.picture_arrived(&generation.assets, &image);
                } else {
                    gpu.renderer.upload_rows(&generation.assets, &image, 0, rows);
                    self.upload_bytes += rows as usize * image.width as usize * 4;
                    self.partial = Some((image, rows));
                }
            } else {
                self.upload_bytes += image.rgba.len();
                self.picture_arrived(&generation.assets, &image);
            }
        }
        flush(self);
    }

    /// Lays the sprite atlas out for `generation`, with room for the live drawing cels' slots.
    fn sync_atlas(&mut self, generation: &Arc<Generation>) {
        self.sync_atlas_layout(generation);
        // A revision may have appended pictures to a page that was there: the table of pictures must know them.
        if self.gpu.as_mut().is_some_and(|gpu| gpu.renderer.sync_pictures(&generation.assets)) {
            self.atlas_serial += 1;
        }
    }

    /// The layout of the sprite texture for `generation`.
    fn sync_atlas_layout(&mut self, generation: &Arc<Generation>) {
        let layout = (generation.lineage, generation.assets.pages);
        let live_pages = self.live.pages();
        if self.gpu.is_none() {
            if self.atlas_of != Some(layout) || live_pages != self.live_pages {
                self.atlas_of = Some(layout);
                self.live_pages = live_pages;
                self.atlas_serial += 1;
                self.live.rewrite_all();
                self.flush_live();
            }
            return;
        }
        if styk_engine::on_demand(&generation.assets, self.engine.atlas_pages()) {
            return self.sync_atlas_resident(generation, live_pages);
        }
        let holds_pages = self.gpu.as_ref().is_some_and(|gpu| gpu.renderer.holds_pages());
        let appended = self.residency.is_none() && holds_pages && self.atlas_of.is_some_and(|(lineage, before)| lineage == layout.0 && before <= generation.assets.pages) && live_pages >= self.live_pages;
        if appended && self.atlas_of != Some(layout) {
            // Pictures are only ever appended: the pages that are in stay in their layers, the live cels' tiles with them. The
            // new pages take free layers, and the live pages (which follow the document's) are moved in the page map only.
            let before = self.atlas_of.map_or(0, |(_, before)| before);
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.renderer.extend_sprites(before, self.live_pages, layout.1, live_pages);
            }
            self.uploaded.move_pages(before, layout.1, self.live_pages);
            self.live_pages = live_pages;
            self.atlas_serial += 1;
            self.atlas_of = Some(layout);
            return;
        }
        if self.atlas_of != Some(layout) || self.residency.is_some() {
            self.residency = None;
            // Another project, or more atlas pages than before: the texture is allocated
            // again and every image decoded so far is uploaded again by the engine.
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.renderer.prepare_sprites_live(&generation.assets, live_pages);
            }
            self.live_pages = live_pages;
            self.atlas_serial += 1;
            self.uploaded.clear();
            if self.atlas_of.is_some_and(|(lineage, _)| lineage == layout.0) {
                self.engine.redecode_images();
            }
            self.atlas_of = Some(layout);
            // The live slots lived in the texture that was replaced.
            self.live.rewrite_all();
            self.flush_live();
        } else if live_pages > self.live_pages {
            // More live slots than pages: the texture grows and keeps what it holds.
            if let Some(gpu) = self.gpu.as_mut() {
                if gpu.renderer.holds_pages() {
                    gpu.renderer.extend_sprites(layout.1, self.live_pages, layout.1, live_pages);
                } else {
                    gpu.renderer.grow_sprites(&generation.assets, live_pages);
                }
            }
            self.live_pages = live_pages;
            self.atlas_serial += 1;
        }
    }

    /// Tells the live cels which of their levels `list` shows at the view `matrix`, and writes
    /// the slots of those that changed while another level was on show, before the frame draws.
    /// A list that shows no live tile leaves the choice as it was.
    fn show_live_levels(&mut self, generation: &Generation, list: &Arc<styk_eval::drawlist::DrawList>, since: Option<(&Arc<styk_eval::drawlist::DrawList>, &[(u32, u32)])>, matrix: [f64; 6]) {
        if self.live.is_empty() {
            return;
        }
        let tiles = self.drawing_runs.of(list, since);
        let levels = styk_eval::live::shown_levels_in(list, tiles, generation.assets.pages, (matrix[0] * matrix[3] - matrix[1] * matrix[2]).abs().sqrt());
        if levels != 0 {
            self.live_shown = levels;
            self.live.set_resident(levels);
            self.flush_live();
        }
    }

    /// While the stage is idle: a slice of the stale slots of the levels beside the ones on show is written, so a zoom
    /// does not write a whole level at once. True while more are left.
    fn warm_live(&mut self) -> bool {
        if self.live.changing(crate::clock()) {
            return false;
        }
        let left = self.live.warm(self.live_shown, LIVE_WARM_SLOTS);
        self.flush_live();
        left > 0
    }

    /// Writes the live slots the cels marked since the last frame into the atlas laid out for the document
    /// drawn last ([`styk_eval::live::LiveCels::take_runs`]): the calls of a frame rewrite the same
    /// neighbourhoods, so each slot is built once and neighbours are written together.
    fn flush_live(&mut self) {
        // The processor's copies of the live slots are at the layer the live pages were at: when they move (or the processor
        // started), they are let go of and every slot is written again.
        if let (Some(processor), Some((_, base))) = (self.processor.as_mut(), self.atlas_of)
            && self.processor_live_base != Some(base)
        {
            if let Some(before) = self.processor_live_base {
                processor.drop_live_from(before.min(base));
            }
            self.processor_live_base = Some(base);
            self.live.rewrite_all();
        }
        let runs = self.live.take_runs();
        let Some((_, base)) = self.atlas_of else { return };
        if let Some(processor) = self.processor.as_mut()
            && !runs.is_empty()
        {
            processor.add_live(base, &runs);
        }
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.upload_live(base, &runs);
        }
        for run in &runs {
            for cell in 0..run.cells {
                let (x, y) = (run.x + styk_eval::drawing::BORDER + cell * styk_eval::live::CELL, run.y + styk_eval::drawing::BORDER);
                self.uploaded.mark(base + run.page, x, y);
                self.live_writes.mark(base + run.page, x, y);
            }
        }
    }

    /// What [`Stage::pictures_pending`] reports after drawing `list`. The list is looked
    /// through only while pictures of the document are still on their way.
    fn pictures_after(&self, list: &styk_eval::drawlist::DrawList) -> u32 {
        let (decoding, decoded) = self.engine.images_backlog();
        // A picture uploaded a few rows a frame is on its way too.
        let decoded = decoded + usize::from(self.partial.is_some());
        if decoding + decoded == 0 || !self.uploaded.lacks(list) {
            PICTURES_COMPLETE
        } else if decoded > 0 {
            PICTURES_DECODED
        } else {
            PICTURES_DECODING
        }
    }

    /// Draws `list`. `before` is the list of the frame on show and the ranges of primitives `list` differs from it in (an edit frame encoded
    /// over it), or `None`: then the frame is drawn whole.
    #[allow(clippy::too_many_arguments)]
    fn draw(&mut self, generation: &Arc<Generation>, list: &Arc<styk_eval::drawlist::DrawList>, camera: Option<styk_eval::doc::Camera>, zoom: f64, pan: [f64; 2], clip_to_artboard: bool, before: Option<(Arc<styk_eval::drawlist::DrawList>, Vec<(u32, u32)>)>) -> Result<bool, JsError> {
        // A lost device draws nothing more (the interface makes a new stage); drawing on it would only raise errors.
        if self.lost.get().is_some() {
            return Ok(false);
        }
        let started = crate::clock();
        self.sync_images(generation);
        let synced = crate::clock();
        // The picture on show stays until the pictures this frame draws are all in the sprite texture.
        let ready = self.pictures_ready(generation, list).or_else(|| self.residency.is_none().then(Vec::new));
        (self.sync_ms, self.ready_ms) = (synced - started, crate::clock() - synced);
        let Some(pages) = ready else { return Ok(false) };
        // A cel the document replaced is drawn from its predecessor's slots, which the new tiles are written over: the picture on show stays
        // until they are all in, and is never a mix of the two.
        if self.uploaded.refilling_in(list) {
            let (decoding, decoded) = self.engine.images_backlog();
            if decoding + decoded > 0 || self.partial.is_some() {
                self.pictures = if decoded > 0 || self.partial.is_some() { PICTURES_DECODED } else { PICTURES_DECODING };
                return Ok(false);
            }
        }
        self.drew_blocks = !list.blocks.is_empty();
        let doc = &generation.prepared.doc;
        // The Draw view turns and mirrors about the artboard's centre, after the scene camera.
        let orientation = styk_eval::view::orientation(self.rotation, self.flip, [pan[0] + doc.canvas[0] as f64 * zoom / 2.0, pan[1] + doc.canvas[1] as f64 * zoom / 2.0]);
        let upright = styk_eval::view::camera_matrix(doc, camera.as_ref(), zoom, pan);
        let m = orientation.map_or(upright, |o| styk_eval::view::compose(o, upright));
        // A list encoded over the one drawn last is laid out as it: its drawing tiles lie where that one's did, but in the ranges it changed.
        self.show_live_levels(generation, list, before.as_ref().map(|(held, ranges)| (held, ranges.as_slice())), m);
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.set_orientation(orientation);
        }
        // The artboard is the scene rectangle under the workspace view alone: the camera moves the scene inside it.
        let (p0, p1) = (pan, [pan[0] + doc.canvas[0] as f64 * zoom, pan[1] + doc.canvas[1] as f64 * zoom]);
        let view = ViewParams {
            matrix: m,
            artboard: [p0[0].min(p1[0]), p0[1].min(p1[1]), p0[0].max(p1[0]), p0[1].max(p1[1])],
            clip_to_artboard,
            clear: [0.0; 4],
            zoom,
            pan,
            stretch: 1.0,
            camera_view: camera.is_some(),
            camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
        };
        // Without a graphics card the frame is drawn on the engine's workers, from the same list and view: the page shows it
        // when it is done (`processor_frame`), the picture on show staying meanwhile.
        if let Some(processor) = self.processor.as_mut() {
            let grid = if self.canvas_drawing { styk_render::DrawingGrid::Destination } else { styk_render::DrawingGrid::World };
            self.processor_list = (list.prims.len(), list.groups.len());
            processor.request(styk_engine::stage_raster::Request { generation: generation.clone(), list: list.clone(), view, orientation, size: self.size, grid });
            self.pictures = self.pictures_after(list);
            self.note_reduced(list);
            self.soft_frames += u64::from(self.loading.placeholders() > 0);
            self.pictures_shown(pages);
            // The live slots written since the device's kept frame say where its next frame differs; it keeps none meanwhile.
            self.live_writes.clear();
            return Ok(true);
        }
        let Some(gpu) = self.gpu.as_mut() else { return Ok(false) };
        let target = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) | wgpu::CurrentSurfaceTexture::Suboptimal(texture) => texture,
            _ => {
                // The surface was lost or is being resized: configure it again and draw next frame.
                gpu.surface.configure(&gpu.device, &gpu.config);
                self.surface_missed = true;
                return Ok(false);
            }
        };
        self.surface_missed = false;
        // What changed since the frame on show: the primitives the list differs in and the live slots written since. The renderer draws
        // that part alone over the frame it kept, when it can (the same view, no pictures but the live slots changed, a plain list).
        if let Some((held, ranges)) = &before {
            let changed = (!Arc::ptr_eq(held, list)).then_some((held.as_ref(), ranges.as_slice()));
            let tiles = self.drawing_runs.of(list, Some((held, ranges.as_slice())));
            if let Some(part) = self.live_writes.part(list, changed, tiles, m) {
                gpu.renderer.redraw_within(part);
            }
        }
        gpu.renderer.set_list(list);
        let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("styk frame") });
        gpu.renderer.render(&mut encoder, &view, self.size);
        {
            let target_view = target.texture.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("styk present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gpu.renderer.present(&mut pass);
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(target);
        self.live_writes.clear();
        self.part_frames += u64::from(gpu.renderer.drew_part());
        self.pictures = self.pictures_after(list);
        self.note_reduced(list);
        self.soft_frames += u64::from(self.loading.placeholders() > 0);
        self.pictures_shown(pages);
        Ok(true)
    }

    /// The frame on show is `list`: its reduced effect clips become the stage's, counted when they change.
    fn note_reduced(&mut self, list: &styk_eval::drawlist::DrawList) {
        if self.reduced_effects != list.reduced_effects {
            self.reduced_effects.clone_from(&list.reduced_effects);
            self.reduced_revision = self.reduced_revision.wrapping_add(1);
        }
    }

    /// Replaces tiles of the drawing cel `id` the interface holds live, so edit frames draw its
    /// pixels before they are published (`styk_eval::live`). `tiles` holds records of the tile
    /// coordinates (two little-endian `i32`) and its 64×64 straight-alpha RGBA pixels; `removed`
    /// pairs of coordinates of tiles that are gone. `float` addresses the floating selection
    /// instead of the cel itself. The cel is hidden until [`Stage::live_cel_show`]. Fails with
    /// "full" when the live slots are used up (the cel is dropped).
    pub fn live_cel_tiles(&mut self, id: &str, float: bool, tiles: &[u8], removed: &[i32]) -> Result<(), JsError> {
        const RECORD: usize = 8 + styk_eval::live::TILE_BYTES;
        if tiles.len() % RECORD != 0 || removed.len() % 2 != 0 {
            return Err(js_error("a live tile list is cut short"));
        }
        let generation = self.engine.generation().ok_or_else(|| js_error("no document is open"))?;
        let mut changes: Vec<((i32, i32), Option<Vec<u8>>)> = tiles
            .chunks_exact(RECORD)
            .map(|record| {
                let coordinate = |at: usize| i32::from_le_bytes(record[at..at + 4].try_into().expect("four bytes"));
                ((coordinate(0), coordinate(4)), Some(record[8..].to_vec()))
            })
            .collect();
        changes.extend(removed.chunks_exact(2).map(|pair| ((pair[0], pair[1]), None)));
        let changed = !changes.is_empty();
        self.live.update(id, float, changes).map_err(|_| js_error("the live drawing slots are full"))?;
        if changed {
            self.live.changed(crate::clock());
        }
        self.sync_atlas(&generation);
        Ok(())
    }

    /// Makes room in the sprite atlas for the live cels' first page now: the texture is allocated when the drawing workspace
    /// opens, not at the first stroke (a first page of tiles, then, only takes a free layer: `Renderer::extend_sprites`).
    pub fn live_cel_reserve(&mut self) -> Result<(), JsError> {
        let generation = self.engine.generation().ok_or_else(|| js_error("no document is open"))?;
        self.live.reserve();
        self.sync_atlas(&generation);
        Ok(())
    }

    /// Chooses what the live cel `id` shows: its own pixels in place of the published cel, and
    /// its floating selection over them.
    pub fn live_cel_show(&mut self, id: &str, base: bool, float: bool) {
        self.live.show(id, base, float);
    }

    /// Sets the transform of the live cel's floating selection: `[a, b, c, d, e, f]` taking cel
    /// pixel `(x, y)` to `(a x + c y + e, b x + d y + f)`.
    pub fn live_cel_matrix(&mut self, id: &str, matrix: &[f64]) -> Result<(), JsError> {
        let matrix: [f64; 6] = matrix.try_into().map_err(|_| js_error("a transform has six numbers"))?;
        if !matrix.iter().all(|v| v.is_finite()) {
            return Err(js_error("a transform has finite numbers"));
        }
        self.live.set_matrix(id, matrix);
        Ok(())
    }

    /// Empties the live cel's floating selection and gives its slots back.
    pub fn live_cel_clear_float(&mut self, id: &str) {
        self.live.clear_float(id);
    }

    /// Lets go of the live cel `id`: edit frames draw its published tiles again.
    pub fn live_cel_drop(&mut self, id: &str) {
        self.live.drop_cel(id);
    }

    /// Lets go of every live cel (another document is open).
    pub fn live_cel_reset(&mut self) {
        self.live.clear();
    }

    /// The live cels held: `{cels, tiles, slots, pages}` as JSON.
    pub fn live_cel_stats(&self) -> String {
        let s = self.live.stats();
        format!("{{\"cels\":{},\"tiles\":{},\"slots\":{},\"pages\":{}}}", s.cels, s.tiles, s.slots, s.pages)
    }

    /// Primitive, isolation group and pass counts of the last frame, its effect layers and
    /// passes, the GPU memory of the effect slots, isolation atlases and depth buffers, and the
    /// glyph masks kept, filled by the last frame and their memory, the picture bytes the last frame
    /// uploaded, the pictures held, whether edges are multisampled and whether effect images are half floats, as JSON.
    pub fn stats(&self) -> String {
        let s = self.gpu.as_ref().map(|gpu| &gpu.renderer.stats);
        let (mut prims, mut groups, mut passes) = s.map_or((0, 0, 0), |s| (s.prims, s.groups, s.passes));
        // Frames drawn on the engine's workers: what they draw, and what drawing them took.
        let processor = match &self.processor {
            Some(processor) => {
                let p = processor.stats();
                (prims, groups, passes) = (self.processor_list.0 as u32, self.processor_list.1 as u32, p.bands);
                format!("{{\"frameMs\":{:.3},\"workMs\":{:.3},\"bands\":{},\"bufferBytes\":{},\"pictureBytes\":{},\"shown\":{},\"replaced\":{}}}", p.frame_ms, p.work_ms, p.bands, p.buffer_bytes, p.picture_bytes, p.shown, p.replaced)
            }
            None => "null".into(),
        };
        let (sprite_pages, sprite_bytes) = self.gpu.as_ref().map_or((0, 0), |gpu| gpu.renderer.sprite_memory());
        let (block_chunks, block_bytes) = self.gpu.as_ref().map_or((0, 0), |gpu| gpu.renderer.block_memory());
        let target_bytes = self.gpu.as_ref().map_or(0, |gpu| gpu.renderer.target_bytes());
        let multisampled = self.gpu.as_ref().is_some_and(|gpu| gpu.renderer.multisampled());
        let soft_bytes = self.gpu.as_ref().map_or(0, |gpu| gpu.renderer.soft_memory());
        let shading_runs = self.shading_runs();
        let float_effects = self.gpu.as_ref().is_some_and(|gpu| gpu.renderer.float_effects());
        let (resident, loads, evictions) = self.residency_stats();
        format!(
            "{{\"prims\":{},\"groups\":{},\"passes\":{},\"downscaled\":{},\"rounds\":{},\"effectLayers\":{},\"effectPasses\":{},\"effectBytes\":{},\"layerBytes\":{},\"depthBytes\":{},\"materialBytes\":{},\"glyphMasks\":{},\"glyphMasksFilled\":{},\"glyphBytes\":{},\"spritePages\":{},\"spriteBytes\":{},\"targetBytes\":{},\"uploadBytes\":{},\"pictures\":{},\"multisampled\":{},\"layoutPages\":{},\"residentPages\":{},\"pageLoads\":{},\"pageEvictions\":{},\"shownPages\":{},\"softFrames\":{},\"softBytes\":{},\"blockChunks\":{},\"blockBytes\":{},\"syncMs\":{:.3},\"readyMs\":{:.3},\"shadingRuns\":{},\"partFrames\":{},\"floatEffects\":{},\"processor\":{}}}",
            prims, groups, passes, s.is_some_and(|s| s.downscaled), s.map_or(0, |s| s.rounds), s.map_or(0, |s| s.effect_layers), s.map_or(0, |s| s.effect_passes), s.map_or(0, |s| s.effect_bytes), s.map_or(0, |s| s.layer_bytes), s.map_or(0, |s| s.depth_bytes), s.map_or(0, |s| s.material_bytes), s.map_or(0, |s| s.glyph_masks), s.map_or(0, |s| s.glyph_masks_filled), s.map_or(0, |s| s.glyph_bytes),
            sprite_pages, sprite_bytes, target_bytes, self.upload_bytes, self.uploaded.len(), multisampled,
            self.atlas_of.map_or(0, |(_, pages)| pages), resident, loads, evictions, self.shown_pages.len(), self.soft_frames, soft_bytes, block_chunks, block_bytes, self.sync_ms, self.ready_ms, shading_runs, self.part_frames, float_effects, processor
        )
    }
}
