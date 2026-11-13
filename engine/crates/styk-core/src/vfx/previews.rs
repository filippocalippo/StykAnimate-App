//! Five fixed catalogue stills. Preparation and rasterization stay on one worker;
//! completed 240×160 RGBA images are shared by the visible tiles (at most 768 KiB).
use super::model::Preview;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use styk_eval::vfx::Kind;
use styk_services::{Cancel, SpawnError, Spawner, worker::Worker};
pub struct Lane {
    worker: Option<Worker<(Kind, Cancel), (Kind, Option<Preview>)>>,
    cache: HashMap<Kind, Option<Preview>>,
    waiting: VecDeque<Kind>,
    flight: Option<Kind>,
    cancel: Cancel,
}
impl Lane {
    pub fn start(spawner: &dyn Spawner, wake: crate::frames::Wake) -> Result<Self, SpawnError> {
        Ok(Self {
            worker: Some(Worker::start(
                spawner,
                "styk VFX previews",
                |(kind, cancel)| (kind, render(kind, &cancel)),
                wake,
            )?),
            cache: HashMap::new(),
            waiting: VecDeque::new(),
            flight: None,
            cancel: Cancel::new(),
        })
    }
    pub fn get(&self, kind: Kind) -> Option<Preview> {
        self.cache.get(&kind).cloned().flatten()
    }
    pub fn request(&mut self, kind: Kind) {
        if kind.is_generator()
            && !self.cache.contains_key(&kind)
            && self.flight != Some(kind)
            && !self.waiting.contains(&kind)
        {
            self.waiting.push_back(kind);
        }
        self.pump();
    }
    fn pump(&mut self) {
        if self.flight.is_none()
            && let (Some(worker), Some(kind)) = (&self.worker, self.waiting.front().copied())
        {
            if worker.submit((kind, self.cancel.clone())).is_ok() {
                self.waiting.pop_front();
                self.flight = Some(kind);
            }
        }
    }
    pub fn poll(&mut self) -> bool {
        let reply = self.worker.as_ref().and_then(Worker::take);
        let changed = reply.is_some();
        if let Some((kind, preview)) = reply {
            self.flight = None;
            self.cache.insert(kind, preview);
        }
        self.pump();
        changed
    }
}
impl Drop for Lane {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(worker) = self.worker.take() {
            worker.shutdown(Box::new(std::mem::take(&mut self.cache)));
        }
    }
}
fn render(kind: Kind, cancel: &Cancel) -> Option<Preview> {
    if cancel.is_cancelled() {
        return None;
    }
    let source = styk_doc::json::parse(include_bytes!("preview-documents.json")).ok()?;
    let source = source.get(kind.name())?;
    let engine = styk_engine::Engine::new(|| 0., styk_engine::Budgets::for_device(None));
    let opened = engine
        .open_document(
            styk_engine::document::OpenSource::Tree {
                document: source.get("document")?.clone(),
                name: "Preview",
            },
            Default::default(),
            &|| cancel.is_cancelled(),
        )
        .ok()?;
    engine.activate(&opened.typed, &opened.tree, 0).ok()?;
    let generation = engine.generation()?;
    let frame = styk_engine::frame_builder::FrameBuilder::default().prepare(
        &generation,
        source.get("tick")?.as_f64()?,
        &Default::default(),
        || 0.,
        || cancel.is_cancelled(),
    )?;
    let framing =
        styk_engine::thumbnails::card(&generation.prepared.doc, frame.camera.as_ref(), 240, 160);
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
    let pixels = styk_raster::render(
        &frame.list,
        &styk_raster::Images::default(),
        &view,
        [240, 160],
        styk_raster::Edges::Smooth,
    )
    .straight();
    engine.stop();
    (!cancel.is_cancelled()).then(|| Preview {
        generation: 1,
        width: 240,
        height: 160,
        rgba: Arc::from(pixels),
    })
}
