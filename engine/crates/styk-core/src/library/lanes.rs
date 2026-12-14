//! The Library's background lanes (D7): the store (listings and asset reads, in order), the thumbnails (a sidecar
//! read and decoded) and the hover preview (one open file, one frame in flight). The interface only `try_lock`s their
//! exchanges; every job has its own [`Cancel`] and the ticket it answers with.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use styk_engine::thumbnails::library::{fitted, LibraryPreview, Stop, SAMPLE, SIZE};
use styk_raster::{DrawingGrid, Edges, Images, PaintContext, Raster, ViewParams};
use styk_services::files::Files;
use styk_services::images::Images as Codec;
use styk_services::worker::Worker;
use styk_services::{Cancel, SpawnError, Spawner};

use super::matte;
use super::model::{Matte, Picture};
use super::store::{Listing, Store, Wrote};
use crate::i18n::Label;

/// What the lanes need, injected at startup (`Core::start_library`).
pub struct Services {
    /// The library's folder (`styk_platform::shell::library_root`); a test passes a temporary one.
    pub root: PathBuf,
    pub files: Arc<dyn Files>,
    pub images: Arc<dyn Codec>,
    /// The engine's clock in milliseconds (the documents host's), which bounds the hover's fitting to 250 ms.
    pub clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// Show in folder.
    pub reveal: Arc<dyn styk_services::shell::reveal::Reveal>,
}

static PICTURES: AtomicU64 = AtomicU64::new(1);
fn picture(width: u32, height: u32, rgba: Vec<u8>) -> Arc<Picture> {
    Arc::new(Picture { id: PICTURES.fetch_add(1, Ordering::Relaxed), width, height, rgba: Arc::from(rgba) })
}

// ---- The store lane ------------------------------------------------------------------------------------------------

pub enum StoreWork {
    List(Arc<str>),
    Read(Arc<str>),
    CreateFolder { folder: Arc<str>, name: String },
    Change { path: Arc<str>, name: Option<String>, folder: Option<Arc<str>> },
    Trash(Arc<str>),
    MobileBin { path: Arc<str>, restore: bool },
    Save { folder: Arc<str>, name: String, ext: &'static str, kind: &'static str, bytes: Arc<[u8]>, png: Arc<[u8]> },
    CachePreview { path: Arc<str>, modified: u64, png: Arc<[u8]>, set: bool },
    Reveal(Arc<str>),
}
impl StoreWork {
    /// A write: what an ordinary quit waits for and session end cancels.
    pub fn writes(&self) -> bool { !matches!(self, StoreWork::List(_) | StoreWork::Read(_) | StoreWork::Reveal(_)) }
}
pub struct StoreJob { pub ticket: u64, pub cancel: Cancel, pub work: StoreWork }
pub enum StoreDone { Listed(Result<Listing, Label>), Read(Result<Arc<[u8]>, Label>), Wrote(Result<Wrote, Label>), Cached(Result<bool, Label>), Revealed(Result<(), Label>) }

pub fn store_lane(spawner: &dyn Spawner, store: Store, reveal: Arc<dyn styk_services::shell::reveal::Reveal>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Worker<StoreJob, (u64, StoreDone)>, SpawnError> {
    Worker::start(spawner, "styk library store", move |job: StoreJob| {
        let cancel = &job.cancel;
        let done = match job.work {
            StoreWork::List(folder) => StoreDone::Listed(store.list(&folder, super::MAX_ENTRIES, cancel)),
            StoreWork::Read(path) => StoreDone::Read(store.read_asset(&path, cancel)),
            StoreWork::CreateFolder { folder, name } => StoreDone::Wrote(store.create_folder(&folder, &name, cancel)),
            StoreWork::Change { path, name, folder } => StoreDone::Wrote(store.change(&path, name.as_deref(), folder.as_deref(), cancel)),
            StoreWork::Trash(path) => StoreDone::Wrote(store.trash(&path, cancel)),
            StoreWork::MobileBin { path, restore } => StoreDone::Wrote(store.mobile_bin(&path, restore, cancel)),
            StoreWork::Save { folder, name, ext, kind, bytes, png } => StoreDone::Wrote(store.save(&folder, &name, ext, kind, &bytes, &png, cancel)),
            StoreWork::CachePreview { path, modified, png, set } => StoreDone::Cached(store.cache_preview(&path, modified, &png, set, cancel)),
            StoreWork::Reveal(folder) => StoreDone::Revealed(store.folder_on_disk(&folder, cancel).and_then(|path| reveal.open_folder(&path).map_err(|text| Label::Plain(Arc::from(text))))),
        };
        (job.ticket, done)
    }, wake)
}

// ---- The thumbnail lane --------------------------------------------------------------------------------------------

/// A decoded poster no larger than this on its longer side is kept (a saved one is 320).
pub const POSTER_SIDE: u32 = 320;
/// A sidecar whose header names more pixels than this is refused before decoding (a 1 MiB PNG can name far more).
pub const MAX_DECODE_PIXELS: u64 = 4096 * 4096;

pub enum ThumbWork {
    /// A card's preview: its sidecar, else (`generate`) one drawn from the asset, whose PNG comes back to be cached.
    Card { path: Arc<str>, generate: bool },
    /// The 320 px poster of an asset about to be saved (Add selection).
    Poster { bytes: Arc<[u8]>, ext: &'static str },
}
pub struct ThumbJob { pub ticket: u64, pub cancel: Cancel, pub work: ThumbWork }
/// A drawn preview: the picture, its matte, and (when it was generated) the PNG to keep and whether the file is a set.
pub struct Drawn { pub picture: Arc<Picture>, pub matte: Matte, pub png: Option<Arc<[u8]>>, pub set: bool }
/// `None`: no usable preview (the person glyph), or the poster could not be drawn.
pub type ThumbDone = (u64, Option<Drawn>);

pub fn thumb_lane(spawner: &dyn Spawner, store: Store, images: Arc<dyn Codec>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Worker<ThumbJob, ThumbDone>, SpawnError> {
    let mut raster = Raster::new(Edges::Smooth);
    Worker::start(spawner, "styk library thumbnails", move |job: ThumbJob| {
        let stop = || job.cancel.is_cancelled();
        let drawn = match job.work {
            ThumbWork::Card { path, generate } => (|| {
                if let Some(bytes) = store.read_preview(&path, &job.cancel).ok().flatten() {
                    if stop() { return None; }
                    let decoded = images.decode_png(&bytes, MAX_DECODE_PIXELS).ok()?;
                    let (width, height, rgba) = matte::fit(decoded.width, decoded.height, decoded.rgba, POSTER_SIDE);
                    let chosen = matte::choose(&matte::sample(width, height, &rgba, matte::SAMPLE));
                    return Some(Drawn { picture: picture(width, height, rgba), matte: chosen, png: None, set: false });
                }
                if !generate { return None; }
                // A file copied in without a preview: drawn by the engine, one at a time (`loadThumbnail`'s repair).
                let bytes = store.read_asset(&path, &job.cancel).ok()?;
                let ext = super::store::extension(&path)?;
                poster(&mut raster, images.as_ref(), &bytes, ext, &stop)
            })(),
            ThumbWork::Poster { bytes, ext } => poster(&mut raster, images.as_ref(), &bytes, ext, &stop),
        };
        raster.release();
        (job.ticket, drawn)
    }, wake)
}

/// `libraryPreview(file)`: the engine's poster of a file, 320 px, as a picture, its matte and its PNG.
fn poster(raster: &mut Raster, images: &dyn Codec, bytes: &[u8], ext: &str, stop: Stop<'_>) -> Option<Drawn> {
    let preview = LibraryPreview::open_until(bytes, ext, stop).ok()??;
    let (sample, bounds) = preview.poster_until(stop)?;
    let mut pictures = Images::default();
    for image in preview.images() { pictures.add_shared(preview.assets(), Arc::new(image)); }
    let pixels = draw(raster, &pictures, &sample.list, bounds, SIZE, stop)?;
    let png = images.encode_png(SIZE, SIZE, &pixels).ok()?;
    // `report.keyframes[0].objects.length > 1 ? 'set' : kind`.
    let set = preview.doc().keyframes.first().is_some_and(|frame| frame.objects.len() > 1);
    let chosen = matte::choose(&matte::sample(SIZE, SIZE, &pixels, matte::SAMPLE));
    Some(Drawn { picture: picture(SIZE, SIZE, pixels), matte: chosen, png: Some(Arc::from(png)), set })
}

// ---- The hover lane ------------------------------------------------------------------------------------------------

pub enum HoverWork {
    /// Read the clip and fit its animation: answers `Opened`.
    Open(Arc<str>),
    /// The frame at `elapsed` seconds of the open clip: answers `Frame`.
    Frame(f64),
    /// Close the open clip (answers nothing the panel waits for).
    Close,
}
pub struct HoverJob { pub session: u64, pub cancel: Cancel, pub work: HoverWork }
pub enum HoverDone {
    Opened { fps: f64, duration: f64, matte: Matte },
    Frame { picture: Arc<Picture>, tick: f64 },
    /// The clip cannot be read or drawn, or the lane was told to stop.
    Failed,
    Closed,
}

struct Open { session: u64, preview: LibraryPreview, images: Images }

pub fn hover_lane(spawner: &dyn Spawner, store: Store, clock: Arc<dyn Fn() -> f64 + Send + Sync>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Worker<HoverJob, (u64, HoverDone)>, SpawnError> {
    let mut open: Option<Open> = None;
    let mut raster = Raster::new(Edges::Smooth);
    Worker::start(spawner, "styk library hover", move |job: HoverJob| {
        let stop = || job.cancel.is_cancelled();
        let done = match job.work {
            HoverWork::Close => { open = None; raster.release(); HoverDone::Closed }
            HoverWork::Open(path) => {
                open = None;
                (|| {
                    let bytes = store.read_asset(&path, &job.cancel).ok()?;
                    let extension = super::store::extension(&path)?;
                    let mut preview = LibraryPreview::open_until(&bytes, extension, &stop).ok()??;
                    drop(bytes);
                    let samples = preview.begin_until(&*clock, &stop)?;
                    let mut images = Images::default();
                    for image in preview.images() { images.add_shared(preview.assets(), Arc::new(image)); }
                    // One backdrop for the whole hover, chosen across the samples' colours (`begin`).
                    let mut pixels = Vec::with_capacity(samples.len() * (SAMPLE * SAMPLE * 4) as usize);
                    for (sample, bounds) in &samples {
                        if stop() { return None; }
                        pixels.extend(draw(&mut raster, &images, &sample.list, *bounds, SAMPLE, &stop)?);
                    }
                    let opened = HoverDone::Opened { fps: preview.fps, duration: preview.duration, matte: matte::choose(&pixels) };
                    open = Some(Open { session: job.session, preview, images });
                    Some(opened)
                })().unwrap_or(HoverDone::Failed)
            }
            HoverWork::Frame(elapsed) => match open.as_mut().filter(|open| open.session == job.session) {
                // Told to stop inside the frame's evaluation, geometry or rasterisation, it answers nothing usable.
                Some(open) => match open.preview.frame_until(elapsed, &stop).and_then(|(sample, bounds, tick)| draw(&mut raster, &open.images, &sample.list, bounds, SIZE, &stop).map(|pixels| (pixels, tick))) {
                    Some((pixels, tick)) => HoverDone::Frame { picture: picture(SIZE, SIZE, pixels), tick },
                    None => HoverDone::Failed,
                },
                _ => HoverDone::Failed,
            },
        };
        (job.session, done)
    }, wake)
}

/// The library preview's view (`styk-wasm`'s `draw`): `bounds` fitted into a `size` square on transparency,
/// rasterised with the renderer's own checkpoints (`None` once `stop` answers true).
fn draw(raster: &mut Raster, images: &Images, list: &Arc<styk_draw::DrawList>, bounds: [f64; 4], size: u32, stop: Stop<'_>) -> Option<Vec<u8>> {
    let framing = fitted(bounds, size);
    let view = ViewParams {
        matrix: framing.matrix, artboard: framing.artboard, clip_to_artboard: false, clear: [0.0; 4], zoom: framing.zoom,
        pan: framing.pan, stretch: 1.0, camera_view: false, camera_limit: styk_render::CAMERA_PREVIEW_LIMIT,
    };
    raster.set_drawing_grid(DrawingGrid::Destination);
    raster.set_paint_context(PaintContext::Native);
    raster.render_cancellable(list, images, &view, [size, size], stop).map(|frame| frame.straight())
}
