//! The stage's frame drawn on the CPU (`styk-raster`), seen as the GPU painter sees it (`painter::frame_view`): the picture
//! a front end without a graphics device shows, and the one a test compares a device's picture with (docs/ANDROID.md, "The
//! Kotlin API"). It draws the frame the stage's own demand asked for, once the frame scheduler has it; nothing is drawn on a
//! worker of its own, so it costs the calling thread the frame's rasterizing.

use super::Host;

/// What the CPU picture keeps between frames: the pictures of the document generation it drew last, decoded once.
#[derive(Default)]
pub struct CpuPictures {
    generation: Option<u64>,
    images: styk_raster::Images,
}

/// The stage's newest frame as straight RGBA at the presentation's size, or `None` until the scheduler has the frame the
/// stage asked for.
pub(super) fn picture(host: &Host, kept: &mut CpuPictures) -> Option<(Vec<u8>, [u32; 2])> {
    let input = host.presentation.clone()?;
    let ticket = host.frames().stage_ticket()?;
    let ready = ticket.read().ok()??;
    let (view, orientation) = super::painter::frame_view(&input, &ready);
    let generation = &ready.generation;
    if kept.generation != Some(generation.id) {
        kept.images = styk_raster::decode_all(&generation.prepared.doc, &generation.assets);
        kept.generation = Some(generation.id);
    }
    let mut raster = styk_raster::Raster::new(styk_raster::Edges::Smooth);
    raster.set_orientation(orientation);
    let frame = raster.render(&ready.frame.list, &kept.images, &view, input.size);
    Some((frame.straight(), input.size))
}
