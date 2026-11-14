//! The proof's painter: the frame of a tick of a [`Document`], fitted and centred on a light grey card as frame thumbnails
//! frame it (`styk_engine::thumbnails::card`), drawn by `styk-render` on the stage's device or by `styk-raster` on the CPU.
//! Replaced when the application core is bound (its stage painter draws the core's view instead).
//!
//! Pictures: the document's engine threads decode them; the painter takes every one decoded into the renderer it draws with
//! before it draws, and a frame is drawn only once none is missing (never a frame without its pictures). A renderer that
//! goes (a lost device, the CPU after the GPU) took pictures the next one does not have: the document decodes them again.
//!
//! What it drew last is kept ([`Shown`]) for the test that compares the surface with the CPU rasterizer's picture of the
//! same draw list ([`cpu_picture`]).

use std::sync::{Arc, Mutex};

use styk_engine::thumbnails::{card, CARD};
use styk_engine::{FrameData, Generation};
use styk_eval::drawlist::DrawList;
use styk_raster::{Edges, Images, Raster};
use styk_render::{wgpu, Renderer, ViewParams};

use crate::document::Document;
use crate::failure::Failure;
use crate::stage::{Gpu, Painter};

/// Pixels of pictures handed to the renderer at a time (the browser's stage uploads as much a frame).
const UPLOAD_BYTES: usize = 8 << 20;

/// What the painter drew last: the draw list, the view and the size, with the document they came from.
#[derive(Clone)]
pub struct Shown {
    pub generation: Arc<Generation>,
    pub list: Arc<DrawList>,
    pub view: ViewParams,
    pub size: [u32; 2],
    pub tick: u32,
}

pub type ShownSlot = Arc<Mutex<Option<Shown>>>;

pub struct DocumentPainter {
    document: Option<Arc<Document>>,
    tick: u32,
    requested: bool,
    /// The frame of `tick`, once a thread prepared it.
    frame: Option<Arc<FrameData>>,
    renderer: Option<Renderer>,
    raster: Raster,
    cpu_images: Images,
    /// The renderer in use took pictures from the document.
    taken: bool,
    /// Pictures were taken by a renderer that is gone: the document decodes them again before the next frame.
    stale: bool,
    shown: ShownSlot,
    /// A test's: draw with one sample per pixel instead of the renderer's four (the Mali GLES experiment).
    single_sample: bool,
}

impl Default for DocumentPainter {
    fn default() -> Self {
        DocumentPainter::new()
    }
}

impl DocumentPainter {
    pub fn new() -> DocumentPainter {
        DocumentPainter {
            document: None,
            tick: 0,
            requested: false,
            frame: None,
            renderer: None,
            raster: Raster::new(Edges::Smooth),
            cpu_images: Images::default(),
            taken: false,
            stale: false,
            shown: Arc::default(),
            single_sample: false,
        }
    }

    /// Draws with one sample per pixel from now on (tests: whether a GPU's multisampled depth is what fails it).
    pub fn set_single_sample(&mut self, single: bool) {
        self.single_sample = single;
        if let Some(renderer) = &mut self.renderer {
            renderer.set_multisampled(!single);
        }
    }

    /// What the painter drew last, read from any thread.
    pub fn shown(&self) -> ShownSlot {
        self.shown.clone()
    }

    /// Shows the frame of `tick` of `document` from now on.
    pub fn show(&mut self, document: Arc<Document>, tick: u32) {
        let other = !self.document.as_ref().is_some_and(|held| Arc::ptr_eq(held, &document));
        if other {
            // What was made for the other document goes, its frame too (at the same tick it is still the other document's);
            // the new one's pictures have not been taken by anyone.
            self.renderer = None;
            self.cpu_images = Images::default();
            self.raster.release();
            (self.taken, self.stale) = (false, false);
            *self.shown.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        self.document = Some(document);
        if other || self.tick != tick || self.frame.is_none() {
            (self.tick, self.requested, self.frame) = (tick, false, None);
        }
    }

    /// Shows the card alone and lets go of the document.
    pub fn clear(&mut self) {
        *self = DocumentPainter { shown: self.shown.clone(), ..DocumentPainter::new() };
        *self.shown.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn view(&self, size: [u32; 2]) -> ViewParams {
        let (doc, camera) = match (&self.document, &self.frame) {
            (Some(document), Some(frame)) => (Some(&document.generation().prepared.doc), frame.camera.as_ref()),
            _ => (None, None),
        };
        view_of(doc.map(|doc| &**doc), camera, size)
    }

    fn record(&self, view: ViewParams, size: [u32; 2]) {
        let shown = match (&self.document, &self.frame) {
            (Some(document), Some(frame)) => Some(Shown { generation: document.generation().clone(), list: frame.list.clone(), view, size, tick: self.tick }),
            _ => None,
        };
        *self.shown.lock().unwrap_or_else(|e| e.into_inner()) = shown;
    }
}

/// The view a frame is drawn with at `size`: the canvas fitted and centred on the card, through the scene camera.
pub fn view_of(doc: Option<&styk_eval::doc::Document>, camera: Option<&styk_eval::doc::Camera>, size: [u32; 2]) -> ViewParams {
    let framing = match doc {
        Some(doc) => card(doc, camera, size[0], size[1]),
        None => card(&styk_eval::doc::Document::default(), None, size[0], size[1]),
    };
    ViewParams {
        matrix: framing.matrix,
        artboard: framing.artboard,
        clip_to_artboard: true,
        clear: CARD,
        zoom: framing.zoom,
        pan: framing.pan,
        stretch: 1.0,
        camera_view: true,
        camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
    }
}

/// The CPU rasterizer's picture of what was shown, straight RGBA, with every picture of its document decoded here: the
/// reference a surface's picture is compared with (on the calling thread; a test's).
pub fn cpu_picture(shown: &Shown) -> Vec<u8> {
    let images = styk_raster::decode_all(&shown.generation.prepared.doc, &shown.generation.assets);
    styk_raster::render(&shown.list, &images, &shown.view, shown.size, Edges::Smooth).straight()
}

/// The card colour as 8-bit premultiplied RGBA (opaque, so the same straight).
fn card_pixel() -> [u8; 4] {
    CARD.map(|c| (c * 255.0).round() as u8)
}

impl Painter for DocumentPainter {
    fn gpu_ready(&mut self, _gpu: &Gpu) {
        // The renderer is made at the first frame, on the device the stage hands then.
        self.renderer = None;
    }

    fn gpu_gone(&mut self) {
        self.renderer = None;
        if self.taken {
            (self.taken, self.stale) = (false, true);
        }
    }

    fn prepare(&mut self, gpu: Option<&Gpu>, _size: [u32; 2]) -> Result<bool, Failure> {
        let Some(document) = self.document.clone() else { return Ok(true) };
        document.check()?;
        if self.stale {
            document.redecode_pictures();
            self.stale = false;
        }
        let generation = document.generation().clone();
        // Pictures first: they wait under a budget for a renderer to take them, and the frame waits for them.
        match gpu {
            Some(gpu) => {
                let renderer = self.renderer.get_or_insert_with(|| {
                    let mut renderer = Renderer::new(gpu.device, gpu.queue, gpu.format);
                    renderer.prepare_sprites(&generation.assets);
                    if self.single_sample {
                        renderer.set_multisampled(false);
                    }
                    renderer
                });
                loop {
                    let pictures = document.take_pictures(UPLOAD_BYTES);
                    if pictures.is_empty() {
                        break;
                    }
                    self.taken = true;
                    renderer.upload_images(&generation.assets, pictures.iter().map(|picture| &**picture));
                }
            }
            None => loop {
                let pictures = document.take_pictures(UPLOAD_BYTES);
                if pictures.is_empty() {
                    break;
                }
                self.taken = true;
                for picture in pictures {
                    self.cpu_images.add_shared(&generation.assets, picture);
                }
            },
        }
        if self.frame.is_none() {
            if !self.requested {
                document.request(self.tick);
                self.requested = true;
            }
            self.frame = document.frame(self.tick)?;
        }
        Ok(self.frame.is_some() && document.pictures_pending() == 0)
    }

    fn paint_gpu(&mut self, _gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, size: [u32; 2]) {
        let view = self.view(size);
        let drawn = match (&mut self.renderer, &self.frame) {
            (Some(renderer), Some(frame)) => {
                renderer.set_list(&frame.list);
                renderer.render(encoder, &view, size);
                true
            }
            _ => false,
        };
        let [r, g, b, a] = CARD;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("styk android present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if drawn && let Some(renderer) = &self.renderer {
            renderer.present(&mut pass);
        }
        drop(pass);
        self.record(view, size);
    }

    fn paint_cpu(&mut self, size: [u32; 2]) -> Vec<u8> {
        let view = self.view(size);
        let pixels = match &self.frame {
            Some(frame) => self.raster.render(&frame.list, &self.cpu_images, &view, size).pixels,
            None => card_pixel().repeat(size[0] as usize * size[1] as usize),
        };
        self.record(view, size);
        pixels
    }
}
