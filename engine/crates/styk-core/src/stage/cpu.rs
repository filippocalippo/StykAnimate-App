//! The stage's frame drawn on the CPU (`styk-raster`), seen as the GPU painter sees it (`painter::frame_view`): the picture
//! a front end without a graphics device shows, and the one a test compares a device's picture with (docs/ANDROID.md, "The
//! Kotlin API"). It draws the frame the stage's own demand asked for, once the frame scheduler has it; nothing is drawn on a
//! worker of its own, so it costs the calling thread the frame's rasterizing.

use super::Host;

/// What the CPU picture keeps between frames: the pictures of the document generation it drew last, decoded once. A
/// generation's id counts within its document, so the pictures are kept by document and generation: another project shown
/// at the same generation never draws with the pictures of the one before.
#[derive(Default)]
pub struct CpuPictures {
    generation: Option<(u64, u64)>,
    images: styk_raster::Images,
    /// For an actual CPU surface this becomes the shown frame only after its window post succeeded.
    pub(super) rendered: Option<std::sync::Arc<Shown>>,
}

pub(super) struct Shown {
    pub key: super::PaintKey,
    pub matrix: [f64; 6],
    pub handles: Option<std::sync::Arc<styk_eval::picking::Handles>>,
}

/// The stage's newest frame as straight RGBA at the presentation's size, or `None` until the scheduler has the frame the
/// stage asked for.
pub(super) fn picture(host: &Host, kept: &mut CpuPictures) -> Option<(Vec<u8>, [u32; 2])> {
    let input = host.presentation.clone()?;
    let ticket = host.frames().stage_ticket()?;
    let ready = ticket.read().ok()??;
    let (view, orientation) = super::painter::frame_view(&input, &ready);
    let generation = &ready.generation;
    let which = (ready.key.document, generation.id);
    if kept.generation != Some(which) {
        kept.images = styk_raster::decode_all(&generation.prepared.doc, &generation.assets);
        kept.generation = Some(which);
    }
    let mut raster = styk_raster::Raster::new(styk_raster::Edges::Smooth);
    raster.set_orientation(orientation);
    let frame = raster.render(&ready.frame.list, &kept.images, &view, input.size);
    let size = input.size;
    kept.rendered = Some(std::sync::Arc::new(Shown {
        key: super::PaintKey { prepared: ticket.key().clone(), view: input },
        matrix: view.matrix,
        handles: ready.handles.clone(),
    }));
    Some((frame.straight(), size))
}
