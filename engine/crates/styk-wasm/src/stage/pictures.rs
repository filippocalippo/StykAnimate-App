//! The stage's pictures for a document whose sprite layout has more pages than the sprite texture keeps
//! (`styk_engine::Residency`, docs/engine/memory.md): every picture has a soft copy in the soft atlas, always resident
//! (a few MiB: `styk_eval::assets::soften_image`), so a frame draws at once; the pages a frame shows are given layers,
//! the pictures of a page are decoded and uploaded one at a time when a frame needs them (or, ahead of one, when the
//! document's table of what each tick draws says playback or the person is about to), and the soft copy gives way to
//! the picture in one frame when it lands. A frame whose picture has no soft copy yet (a document just opened) waits:
//! the picture on show stays.

use std::collections::{HashMap, HashSet};

use styk_engine::{Acquired, CelIndex, DecodedImage, PlaceIndex, Residency};
use styk_eval::drawlist::DrawList;

use super::*;

/// Maximum sprite texture layers on the stage: keeps the single 4,096² RGBA8 array texture below D3D12's 2 GiB
/// single-resource cap (32 layers = 2 GiB) and within the device's `max_texture_array_layers`.
const MAX_STAGE_LAYERS: u32 = 24;

/// What [`Stage::pictures_ready_for_view`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewPictures {
    /// Every picture is in the sprite texture (or cannot be had): the view is final.
    Sharp,
    /// Some pictures are drawn from their soft copies and asked for sharp.
    Soft,
    /// A picture has no soft copy yet: nothing to draw it from.
    Wait,
}

/// Ticks after the one playback shows whose pictures are loaded ahead of it.
const PLAY_AHEAD: u32 = 72;
/// Ticks on each side of a tick the person went to (a jump, a drag) whose pictures are loaded.
const HINT_SPAN: u32 = 12;
/// Times a picture the engine could not decode for want of memory is asked for again before the frame stops waiting.
const RETRIES: u8 = 3;

/// What the stage holds of the pictures and drawing cels it asked for.
#[derive(Default)]
pub(super) struct Loading {
    /// Pictures (indices into the document's images) asked of the engine and not uploaded yet, by times asked.
    asked: HashMap<u32, u8>,
    /// Pictures that cannot be decoded: not waited for.
    lost: HashSet<u32>,
    /// Drawing cels (keys in `Assets::cels`) asked of the engine and not fully uploaded yet, by times asked.
    cels_asked: HashMap<usize, u8>,
    /// Drawing cels that cannot be decoded or fit in the stage's layer budget: not waited for.
    cels_lost: HashSet<usize>,
    /// What decoding the pictures of the document is mapped to (rebuilt for every revision).
    index: Option<(u64, Arc<PlaceIndex>)>,
    /// Which drawing cel each tile slot belongs to and which pages it lies on (rebuilt when the layout changes).
    cel_index: Option<(u64, Arc<CelIndex>)>,
    /// The pictures refused for want of memory the last time they were counted.
    refused: usize,
    /// A frame waits for pictures or drawing cels, or is drawn with soft ones: what arrives is uploaded as it comes, not a slice a frame.
    waiting: bool,
    /// Pictures (indices into the document's images) whose soft copy is in the soft atlas.
    soft: HashSet<u32>,
    /// Pictures the last frame checked that draw soft.
    placeholders: usize,
}

impl Loading {
    /// Whether uploads are not sliced: a frame is waiting for pictures.
    pub(super) fn waiting(&self) -> bool {
        self.waiting
    }

    /// Pictures the last frame checked that draw soft.
    pub(super) fn placeholders(&self) -> usize {
        self.placeholders
    }
}

impl Stage {
    fn max_stage_layers(&self) -> u32 {
        self.gpu.as_ref().map_or(MAX_STAGE_LAYERS, |gpu| gpu.device.limits().max_texture_array_layers).min(MAX_STAGE_LAYERS).max(2)
    }

    fn place_index(&mut self, generation: &Generation) -> Arc<PlaceIndex> {
        if let Some((id, index)) = &self.loading.index
            && *id == generation.id
        {
            return index.clone();
        }
        let index = Arc::new(PlaceIndex::new(&generation.assets));
        self.loading.index = Some((generation.id, index.clone()));
        index
    }

    fn cel_index(&mut self, generation: &Generation) -> Arc<CelIndex> {
        let key = if generation.assets.id() != 0 { generation.assets.id() } else { generation.id };
        if let Some((id, index)) = &self.loading.cel_index
            && *id == key
        {
            return index.clone();
        }
        let index = Arc::new(CelIndex::new(&generation.assets));
        self.loading.cel_index = Some((key, index.clone()));
        index
    }

    /// The pages of `pictures`, ascending.
    fn pages_of_pictures(generation: &Generation, pictures: &[u32]) -> Vec<u32> {
        let mut pages: Vec<u32> = pictures.iter().filter_map(|&picture| generation.assets.atlas.get(picture as usize).filter(|entry| entry.valid).map(|entry| entry.layer)).collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    /// The pages of `cels`, ascending.
    fn pages_of_cels(cel_index: &CelIndex, cels: &[usize]) -> Vec<u32> {
        let mut pages: Vec<u32> = cels.iter().flat_map(|&cel| cel_index.pages_of(cel).iter().copied()).collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }

    /// Gives layers to the pages the residency just assigned: the sprite texture grows if it must, the pages that left
    /// lose their pictures and drawing cels (the stage forgets they were uploaded or asked for) and the new ones are mapped.
    fn give_layers(&mut self, generation: &Generation, given: Vec<(u32, u32, Option<u32>)>) {
        if given.is_empty() {
            return;
        }
        let has_evicted = given.iter().any(|(_, _, evicted)| evicted.is_some());
        let cel_index = has_evicted.then(|| self.cel_index(generation));
        let Some(residency) = self.residency.as_ref() else { return };
        let layers = residency.layers();
        let Some(gpu) = self.gpu.as_mut() else { return };
        if layers > gpu.renderer.sprite_memory().0 {
            gpu.renderer.resize_sprite_layers(layers);
            self.atlas_serial += 1;
        }
        for (page, layer, evicted) in given {
            if let Some(old) = evicted {
                gpu.renderer.map_sprite_page(old, None);
                self.uploaded.forget_page(old);
                // The pictures of that page draw their soft copies from now on.
                for picture in styk_engine::images_on(&generation.assets, old) {
                    gpu.renderer.set_picture(&generation.assets.atlas[picture], None);
                }
                let on_old = |picture: &u32| generation.assets.atlas.get(*picture as usize).is_some_and(|entry| entry.layer == old);
                self.loading.asked.retain(|picture, _| !on_old(picture));
                self.loading.lost.retain(|picture| !on_old(picture));
                if let Some(cel_index) = &cel_index {
                    for &cel in cel_index.on_page(old) {
                        self.loading.cels_asked.remove(&cel);
                        self.loading.cels_lost.remove(&cel);
                    }
                }
                // Rows or tiles of that page still to go would land in whatever the layer holds next.
                let partial_on_old = self.partial.as_ref().is_some_and(|(image, _)| {
                    if image.drawing {
                        generation.assets.drawing.get(image.index as usize).is_some_and(|entry| entry.layer == old)
                    } else {
                        on_old(&image.index)
                    }
                });
                if partial_on_old {
                    self.partial = None;
                }
            }
            gpu.renderer.map_sprite_page(page, Some(layer));
            self.uploaded.forget_page(page);
        }
        gpu.renderer.flush_sprite_map();
        gpu.renderer.flush_pictures();
    }

    /// Asks for the pictures `wanted` (indices into the document's images) that are not in the sprite texture or on
    /// their way: their pages are given layers (the least recently shown page leaves; pages in `protect`, the frame
    /// on show and what was asked for before in this call stay), and the engine decodes them, `urgent` ones ahead of
    /// the queue. With `grow` the texture gets a layer for a page nothing can leave for (the frame about to be drawn),
    /// up to `max_stage_layers`; without, the first picture whose page finds none ends the call and false is returned.
    fn request_pictures(&mut self, generation: &Arc<Generation>, wanted: &[u32], protect: &[u32], grow: bool, urgent: bool) -> bool {
        let max_layers = self.max_stage_layers();
        let Some(residency) = self.residency.as_mut() else { return true };
        let mut keep = protect.to_vec();
        // The frame about to be drawn keeps every page it draws from; what is loaded ahead of it, nearest first, keeps the
        // pages of the pictures before it only, so a page needed sooner may take the layer of one needed later.
        if grow {
            keep.extend(Self::pages_of_pictures(generation, wanted));
        }
        let (mut complete, mut given, mut decode, mut raise) = (true, Vec::new(), Vec::new(), Vec::new());
        for &picture in wanted {
            let Some(entry) = generation.assets.atlas.get(picture as usize).filter(|entry| entry.valid) else { continue };
            if !grow {
                keep.push(entry.layer);
            }
            if self.uploaded.has(entry) || self.loading.lost.contains(&picture) {
                continue;
            }
            if self.loading.asked.contains_key(&picture) {
                // Asked for before, behind the queue (the ticks ahead, a thumbnail): a frame that waits for it now has it decoded first.
                if urgent {
                    raise.push(picture as usize);
                }
                continue;
            }
            if entry.layer >= styk_render::MAX_PAGES {
                // A page the renderer has no row for: nothing of it is drawn.
                self.loading.lost.insert(picture);
                continue;
            }
            let can_grow = grow && residency.layers() < max_layers;
            match residency.acquire(entry.layer, &keep, can_grow) {
                Acquired::Resident(_) => {}
                Acquired::Given { layer, evicted } => given.push((entry.layer, layer, evicted)),
                Acquired::Full => {
                    complete = false;
                    if grow {
                        self.loading.lost.insert(picture);
                        continue;
                    }
                    break;
                }
            }
            decode.push(picture);
        }
        self.give_layers(generation, given);
        for &picture in &decode {
            *self.loading.asked.entry(picture).or_insert(0) += 1;
        }
        let decode: Vec<usize> = decode.into_iter().map(|picture| picture as usize).collect();
        self.engine.decode_images(generation, &decode, urgent);
        self.engine.promote_images(generation, &raise);
        complete
    }

    /// Asks for the drawing cels `wanted` (keys in `Assets::cels`) that are not fully in the sprite texture or on their way.
    fn request_cels(&mut self, generation: &Arc<Generation>, wanted: &[usize], protect: &[u32], grow: bool, urgent: bool) -> bool {
        if wanted.is_empty() {
            return true;
        }
        let cel_index = self.cel_index(generation);
        let max_layers = self.max_stage_layers();
        let Some(residency) = self.residency.as_mut() else { return true };
        let mut keep = protect.to_vec();
        if grow {
            keep.extend(Self::pages_of_cels(&cel_index, wanted));
        }
        let (mut complete, mut given, mut decode, mut raise) = (true, Vec::new(), Vec::new(), Vec::new());
        for &cel in wanted {
            let pages = cel_index.pages_of(cel);
            if !grow {
                keep.extend_from_slice(pages);
            }
            if cel_index.all_uploaded(&generation.assets, &self.uploaded, cel) || self.loading.cels_lost.contains(&cel) {
                continue;
            }
            if self.loading.cels_asked.contains_key(&cel) {
                if urgent {
                    raise.push(cel);
                }
                continue;
            }
            if pages.iter().any(|&page| page >= styk_render::MAX_PAGES) {
                self.loading.cels_lost.insert(cel);
                continue;
            }
            let mut fit = true;
            for &page in pages {
                let can_grow = grow && residency.layers() < max_layers;
                match residency.acquire(page, &keep, can_grow) {
                    Acquired::Resident(_) => {}
                    Acquired::Given { layer, evicted } => given.push((page, layer, evicted)),
                    Acquired::Full => {
                        fit = false;
                        complete = false;
                        break;
                    }
                }
            }
            if !fit {
                if grow {
                    self.loading.cels_lost.insert(cel);
                    continue;
                }
                break;
            }
            decode.push(cel);
        }
        self.give_layers(generation, given);
        for &cel in &decode {
            *self.loading.cels_asked.entry(cel).or_insert(0) += 1;
        }
        self.engine.decode_cels(generation, &decode, urgent);
        self.engine.promote_cels(generation, &raise);
        complete
    }

    fn take_refused_grew(&mut self) -> bool {
        let refused = self.engine.pictures_refused();
        let grew = refused != self.loading.refused;
        self.loading.refused = refused;
        grew
    }

    /// Whether the pictures `wanted` can be drawn: each is in the sprite texture or, unless `sharp`, has its soft copy
    /// (`self.loading.placeholders` counts those that draw soft). One that cannot be decoded is not waited for, and one the
    /// engine refused for want of memory is asked for again a few times first.
    fn pictures_in(&mut self, generation: &Generation, wanted: &[u32], sharp: bool, grew: bool) -> bool {
        let (decoding, decoded) = self.engine.images_backlog();
        // A picture being uploaded a few rows a frame is on its way too.
        let decoded = decoded + usize::from(self.partial.is_some());
        let (mut all, mut placeholders) = (true, 0);
        for &picture in wanted {
            let Some(entry) = generation.assets.atlas.get(picture as usize).filter(|entry| entry.valid) else { continue };
            if self.uploaded.has(entry) {
                continue;
            }
            let soft = !sharp && self.loading.soft.contains(&picture);
            if self.loading.lost.contains(&picture) {
                placeholders += usize::from(soft);
                continue;
            }
            if decoding + decoded == 0 && self.loading.asked.contains_key(&picture) {
                if self.loading.asked.get(&picture).is_some_and(|&times| grew && times < RETRIES) {
                    // Nothing is on its way and the engine refused some: it is asked for again.
                    self.loading.asked.remove(&picture);
                } else {
                    self.loading.asked.remove(&picture);
                    self.loading.lost.insert(picture);
                    placeholders += usize::from(soft);
                    continue;
                }
            }
            if soft {
                placeholders += 1;
            } else {
                all = false;
            }
        }
        self.loading.placeholders = placeholders;
        all
    }

    /// Whether the drawing cels `wanted` have all of their tiles in the sprite texture (or cannot be decoded/held).
    fn cels_in(&mut self, generation: &Generation, wanted: &[usize], grew: bool) -> bool {
        if wanted.is_empty() {
            return true;
        }
        let cel_index = self.cel_index(generation);
        let (decoding, decoded) = self.engine.images_backlog();
        let decoded = decoded + usize::from(self.partial.is_some());
        let mut all = true;
        for &cel in wanted {
            if cel_index.all_uploaded(&generation.assets, &self.uploaded, cel) {
                self.loading.cels_asked.remove(&cel);
                continue;
            }
            if self.loading.cels_lost.contains(&cel) {
                continue;
            }
            if decoding + decoded == 0 && self.loading.cels_asked.contains_key(&cel) {
                if self.loading.cels_asked.get(&cel).is_some_and(|&times| grew && times < RETRIES) {
                    self.loading.cels_asked.remove(&cel);
                } else {
                    self.loading.cels_asked.remove(&cel);
                    self.loading.cels_lost.insert(cel);
                    continue;
                }
            }
            all = false;
        }
        all
    }

    /// Whether the pictures and drawing cels `list` draws are all in the sprite texture, asking for the ones that are not. `None`
    /// until they are (the frame is not drawn: the picture on show stays and [`Stage::pictures_pending`] says what
    /// to wait for); otherwise the pages the list draws. A document that fits the texture has nothing to wait for.
    pub(super) fn pictures_ready(&mut self, generation: &Arc<Generation>, list: &DrawList) -> Option<Vec<u32>> {
        self.residency.as_ref()?;
        let index = self.place_index(generation);
        let cel_index = self.cel_index(generation);
        let wanted = styk_engine::pictures_of(list, &index);
        let wanted_cels = cel_index.of(list);
        let mut pages = Self::pages_of_pictures(generation, &wanted);
        pages.extend(Self::pages_of_cels(&cel_index, &wanted_cels));
        pages.sort_unstable();
        pages.dedup();
        // The frame being drawn takes what it needs, from the pages of the frame before it if it must: that picture
        // is on the screen already.
        if let Some(residency) = self.residency.as_mut() {
            residency.hold(&pages);
            residency.touch(&pages);
        }
        self.request_pictures(generation, &wanted, &pages, true, true);
        self.request_cels(generation, &wanted_cels, &pages, true, true);
        let grew = self.take_refused_grew();
        let ready = self.pictures_in(generation, &wanted, false, grew) && self.cels_in(generation, &wanted_cels, grew);
        // Only a frame that cannot be drawn takes every decoded picture whole: the sharp pictures of a frame drawn soft are
        // uploaded a slice a frame, so no frame waits for the upload of a picture that was not asked for by it.
        self.loading.waiting = !ready;
        if ready {
            return Some(pages);
        }
        let (_, decoded) = self.engine.images_backlog();
        let decoded = decoded + usize::from(self.partial.is_some());
        self.pictures = if decoded > 0 { PICTURES_DECODED } else { PICTURES_DECODING };
        None
    }

    /// Asks for the pictures `wanted` and drawing cels `wanted_cels` of a view that is not the stage's frame (a thumbnail):
    /// each page that is not in the texture takes a layer of the pool the frame on show never holds ([`Residency::acquire_spare`]),
    /// which grows by a layer (within `max_stage_layers`) when the view needs more pages at once than it has, and the engine decodes
    /// them behind everything else. The frame on show and the ticks loaded ahead of it keep their layers.
    fn request_view_pictures(&mut self, generation: &Arc<Generation>, wanted: &[u32], drawn: &[u32], wanted_cels: &[usize], drawn_cels: &[usize]) {
        let cel_index = self.cel_index(generation);
        let max_layers = self.max_stage_layers();
        let Some(residency) = self.residency.as_mut() else { return };
        let mut keep = Self::pages_of_pictures(generation, drawn);
        keep.extend(Self::pages_of_cels(&cel_index, drawn_cels));
        keep.sort_unstable();
        keep.dedup();
        let (mut given, mut decode, mut decode_cels) = (Vec::new(), Vec::new(), Vec::new());
        for &picture in wanted {
            let Some(entry) = generation.assets.atlas.get(picture as usize).filter(|entry| entry.valid) else { continue };
            if self.uploaded.has(entry) || self.loading.asked.contains_key(&picture) || self.loading.lost.contains(&picture) {
                continue;
            }
            if entry.layer >= styk_render::MAX_PAGES {
                self.loading.lost.insert(picture);
                continue;
            }
            let can_grow = residency.layers() < max_layers;
            match residency.acquire_spare(entry.layer, &keep, can_grow) {
                Acquired::Resident(_) => {}
                Acquired::Given { layer, evicted } => given.push((entry.layer, layer, evicted)),
                Acquired::Full => continue,
            }
            decode.push(picture);
        }
        for &cel in wanted_cels {
            if cel_index.all_uploaded(&generation.assets, &self.uploaded, cel) || self.loading.cels_asked.contains_key(&cel) || self.loading.cels_lost.contains(&cel) {
                continue;
            }
            let pages = cel_index.pages_of(cel);
            if pages.iter().any(|&page| page >= styk_render::MAX_PAGES) {
                self.loading.cels_lost.insert(cel);
                continue;
            }
            let mut fit = true;
            for &page in pages {
                let can_grow = residency.layers() < max_layers;
                match residency.acquire_spare(page, &keep, can_grow) {
                    Acquired::Resident(_) => {}
                    Acquired::Given { layer, evicted } => given.push((page, layer, evicted)),
                    Acquired::Full => {
                        fit = false;
                        break;
                    }
                }
            }
            if fit {
                decode_cels.push(cel);
            }
        }
        self.give_layers(generation, given);
        for &picture in &decode {
            *self.loading.asked.entry(picture).or_insert(0) += 1;
        }
        for &cel in &decode_cels {
            *self.loading.cels_asked.entry(cel).or_insert(0) += 1;
        }
        let decode: Vec<usize> = decode.into_iter().map(|picture| picture as usize).collect();
        self.engine.decode_images(generation, &decode, false);
        self.engine.decode_cels(generation, &decode_cels, false);
    }

    /// [`Stage::pictures_ready`] for a view that is not the stage's frame (a thumbnail). A picture that is not in the sprite
    /// texture is drawn from its soft copy, so a thumbnail is never held up by the pictures of a far tick; the sharp pictures
    /// and drawing cels are asked for in the thumbnails' pool of layers ([`Stage::request_view_pictures`]), so they always come,
    /// whatever the frame on show holds. [`ViewPictures::Soft`] says it was drawn so, and is not the thumbnail that is kept: it
    /// is drawn again until every picture is in.
    pub(crate) fn pictures_ready_for_view(&mut self, generation: &Arc<Generation>, list: &DrawList) -> ViewPictures {
        if self.residency.is_none() {
            return if self.engine.images_pending() == 0 { ViewPictures::Sharp } else { ViewPictures::Wait };
        }
        let index = self.place_index(generation);
        let cel_index = self.cel_index(generation);
        let drawn = styk_engine::pictures_of(list, &index);
        let drawn_cels = cel_index.of(list);
        let missing: Vec<u32> = drawn
            .iter()
            .copied()
            .filter(|&picture| generation.assets.atlas.get(picture as usize).is_some_and(|entry| entry.valid && !self.uploaded.has(entry)))
            .collect();
        let missing_cels: Vec<usize> = drawn_cels
            .iter()
            .copied()
            .filter(|&cel| !cel_index.all_uploaded(&generation.assets, &self.uploaded, cel))
            .collect();
        if missing.is_empty() && missing_cels.is_empty() {
            return ViewPictures::Sharp;
        }
        self.request_view_pictures(generation, &missing, &drawn, &missing_cels, &drawn_cels);
        if let Some(residency) = self.residency.as_mut() {
            let mut touch = Self::pages_of_pictures(generation, &missing);
            touch.extend(Self::pages_of_cels(&cel_index, &missing_cels));
            touch.sort_unstable();
            touch.dedup();
            residency.touch(&touch);
        }
        let grew = self.take_refused_grew();
        if !self.pictures_in(generation, &missing, false, grew) || !self.cels_in(generation, &missing_cels, grew) {
            return ViewPictures::Wait;
        }
        // Pictures that cannot be decoded are never sharper than they are.
        if missing.iter().all(|picture| self.loading.lost.contains(picture)) { ViewPictures::Sharp } else { ViewPictures::Soft }
    }

    /// The frame about to be drawn was drawn: its pages are what is on show.
    pub(super) fn pictures_shown(&mut self, pages: Vec<u32>) {
        if let Some(residency) = self.residency.as_mut() {
            residency.hold(&pages);
        }
        self.shown_pages = pages;
    }

    /// Loads the pictures of the ticks `ahead` after `tick` and `behind` before it, nearest first, from the document's
    /// table of what each tick draws (made on the workers when nothing else waits): playback finds them in when it
    /// gets there, and so do the neighbours of a tick the person jumped to. Pages the frame on show needs are not taken;
    /// when no page is free the rest wait for the frame that needs them.
    pub(super) fn prefetch_pictures(&mut self, tick: f64, ahead: u32, behind: u32) {
        if self.residency.is_none() || !tick.is_finite() || tick < 0.0 {
            return;
        }
        let Some(generation) = self.engine.generation() else { return };
        let total = generation.playable_ticks();
        if total == 0 {
            return;
        }
        self.engine.request_picture_table(&generation);
        let cel_index = self.cel_index(&generation);
        let base = tick.floor() as i64;
        let mut wanted: Vec<u32> = Vec::new();
        let mut wanted_cels: Vec<usize> = Vec::new();
        // When each page is next needed: the nearest tick that draws from it.
        let mut uses: HashMap<u32, u32> = HashMap::new();
        for step in 1..=ahead.max(behind) as i64 {
            for (reaches, at) in [(step <= ahead as i64, base + step), (step <= behind as i64, base - step)] {
                if !reaches {
                    continue;
                }
                if let Some(row) = self.engine.tick_assets(generation.id, at.rem_euclid(total as i64) as u32) {
                    for page in Self::pages_of_pictures(&generation, &row.pictures).into_iter().chain(Self::pages_of_cels(&cel_index, &row.cels)) {
                        uses.entry(page).or_insert(step as u32);
                    }
                    let fresh: Vec<u32> = row.pictures.iter().copied().filter(|picture| !wanted.contains(picture)).collect();
                    wanted.extend(fresh);
                    let fresh_cels: Vec<usize> = row.cels.iter().copied().filter(|cel| !wanted_cels.contains(cel)).collect();
                    wanted_cels.extend(fresh_cels);
                }
            }
        }
        if let Some(residency) = self.residency.as_mut() {
            residency.set_next_use(&uses);
        }
        if wanted.is_empty() && wanted_cels.is_empty() {
            return;
        }
        let protect = self.shown_pages.clone();
        if self.request_pictures(&generation, &wanted, &protect, false, false) {
            self.request_cels(&generation, &wanted_cels, &protect, false, false);
        }
    }

    /// The picture on show is the tick `tick` the person went to: the pictures of the ticks around it are loaded.
    pub(super) fn pictures_near(&mut self, tick: f64) {
        self.prefetch_pictures(tick, HINT_SPAN, HINT_SPAN);
    }

    /// Ticks after the one playback shows whose pictures are loaded ahead of it.
    pub(super) fn pictures_ahead(&mut self, tick: f64) {
        self.prefetch_pictures(tick, PLAY_AHEAD, 0);
    }

    /// Whether the pixels of `image` have a place to go (`styk_engine::has_place`).
    pub(super) fn has_place(&self, assets: &styk_eval::assets::Assets, image: &DecodedImage) -> bool {
        self.residency.as_ref().is_none_or(|residency| styk_engine::has_place(residency, assets, image))
    }

    /// A picture was uploaded (or not: the page left while it was decoded). Whether it was.
    pub(super) fn picture_arrived(&mut self, assets: &styk_eval::assets::Assets, image: &DecodedImage) -> bool {
        if image.soft {
            self.loading.soft.insert(image.index);
            return true;
        }
        if image.drawing {
            if let (Some(residency), Some(entry)) = (&self.residency, assets.drawing.get(image.index as usize).filter(|entry| entry.valid))
                && residency.layer_of(entry.layer).is_none()
            {
                return false;
            }
        } else {
            if let (Some(residency), Some(entry)) = (&self.residency, assets.atlas.get(image.index as usize).filter(|entry| entry.valid))
                && residency.layer_of(entry.layer).is_none()
            {
                return false;
            }
            self.loading.asked.remove(&image.index);
        }
        self.uploaded.record(assets, image);
        // The picture is in: its frame draws it, not its soft copy, from the next frame on.
        if let (Some(gpu), Some(residency), Some(entry)) = (self.gpu.as_mut(), &self.residency, assets.atlas.get(image.index as usize).filter(|entry| !image.drawing && entry.valid)) {
            gpu.renderer.set_picture(entry, residency.layer_of(entry.layer));
        }
        true
    }

    /// Lays the sprite texture out for `generation`'s document when its layout has more pages than the texture keeps
    /// ([`styk_engine::on_demand`]): only the live drawing slots keep layers for good; document pictures and published
    /// drawing cels share the bounded working set and are paged in and out on demand, so a project with many drawing
    /// cels never allocates an unbounded GPU texture array.
    pub(super) fn sync_atlas_resident(&mut self, generation: &Arc<Generation>, live_pages: u32) {
        let layout = (generation.lineage, generation.assets.pages);
        let pages = generation.assets.pages;
        if self.atlas_of == Some(layout) && self.residency.is_some() && live_pages <= self.live_pages {
            return;
        }
        let grew = self.residency.is_some() && self.atlas_of.is_some_and(|(lineage, before)| lineage == layout.0 && before <= pages) && live_pages == 0 && self.live_pages == 0;
        if grew {
            // Pictures are only ever appended: the pages that are in stay where they are.
            if let Some(residency) = self.residency.as_mut() {
                residency.extend(pages);
            }
            self.atlas_of = Some(layout);
            return;
        }
        let appended = self.residency.is_some() && self.atlas_of.is_some_and(|(lineage, before)| lineage == layout.0 && before < pages) && live_pages >= self.live_pages && self.live_pages > 0;
        if appended {
            // Document pages were appended before the live ones (the first stroke on a blank exposure adds the cel's page): the
            // live pages keep their layers and the tiles in them, and the new live pages are given layers beside them.
            let before = self.atlas_of.map_or(0, |(_, before)| before);
            let held = self.live_pages;
            self.uploaded.move_pages(before, pages, held);
            let gained = self.residency.as_mut().map(|residency| residency.append_pages(before, pages, held, live_pages)).unwrap_or_default();
            if let Some(gpu) = self.gpu.as_mut() {
                for k in 0..held {
                    if let Some(layer) = self.residency.as_ref().and_then(|residency| residency.layer_of(pages + k)) {
                        gpu.renderer.map_sprite_page(pages + k, Some(layer));
                    }
                }
                for page in before..(pages.min(before + held)) {
                    if self.residency.as_ref().is_some_and(|residency| residency.layer_of(page).is_none()) {
                        gpu.renderer.map_sprite_page(page, None);
                    }
                }
                gpu.renderer.flush_sprite_map();
            }
            self.live_pages = live_pages;
            self.atlas_of = Some(layout);
            self.atlas_serial += 1;
            for page in gained {
                self.pin_page(generation, page);
            }
            return;
        }
        if self.residency.is_some() && self.atlas_of == Some(layout) && live_pages > self.live_pages {
            // More live slots: their pages are given layers beside the ones held.
            if let Some(residency) = self.residency.as_mut() {
                residency.extend(pages + live_pages);
            }
            for page in pages + self.live_pages..pages + live_pages {
                self.pin_page(generation, page);
            }
            self.live_pages = live_pages;
            return;
        }
        // Another project, or a layout that moved the live pages: the texture is allocated with the stage's bounded working set plus live pages.
        let initial_layers = (self.engine.atlas_pages() + live_pages).min(self.max_stage_layers());
        let residency = Residency::new(pages + live_pages, initial_layers);
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.renderer.prepare_sprites_resident(&generation.assets, live_pages, residency.layers());
        }
        self.residency = Some(residency);
        self.shown_pages.clear();
        self.loading = Loading::default();
        self.live_pages = live_pages;
        self.atlas_serial += 1;
        self.uploaded.clear();
        if self.atlas_of.is_some_and(|(lineage, _)| lineage == layout.0) {
            self.engine.redecode_images();
        }
        self.atlas_of = Some(layout);
        for page in pages..pages + live_pages {
            self.pin_page(generation, page);
        }
        // The live slots lived in the texture that was replaced.
        self.live.rewrite_all();
        self.flush_live();
    }

    /// Gives `page` a layer for good (used for live drawing pages).
    fn pin_page(&mut self, generation: &Generation, page: u32) {
        let max_layers = self.max_stage_layers();
        let Some(residency) = self.residency.as_mut() else { return };
        let can_grow = residency.layers() < max_layers;
        if let Acquired::Given { layer, evicted } = residency.acquire(page, &[], can_grow) {
            self.give_layers(generation, vec![(page, layer, evicted)]);
        }
        if let Some(residency) = self.residency.as_mut() {
            residency.pin(page);
        }
    }

    /// Layers the stage's sprite texture keeps pages in, the pages it has in them, the pages loaded and the pages that left.
    pub(super) fn residency_stats(&self) -> (usize, u64, u64) {
        self.residency.as_ref().map_or((0, 0, 0), |residency| (residency.resident(), residency.loads, residency.evictions))
    }
}
