//! Which pages of a document's sprite layout the stage keeps in its sprite texture.
//!
//! The layout (`styk_eval::assets`) gives every picture a place on a 4,096² page, for the whole document, and the draw
//! lists name those places. A document of more than [`ATLAS_PAGES`] pages does not get a texture of its own size: the
//! stage keeps the pages its frames show in a few layers ([`Residency`]), the least recently shown page leaves when
//! another is wanted. Pictures are loaded one at a time into the layer of their page, decoded from the document's
//! encoded bytes ([`crate::Engine::decode_images`]) when a frame (or, ahead of one, the document's table of what each
//! tick draws, [`crate::Engine::picture_row`]) needs them. The texture is bigger than that only when one frame shows
//! more pages.

use std::collections::{HashMap, HashSet};

use styk_draw::{DrawList, F_DRAWING, K_BG_IMAGE, K_IMAGE};
use styk_eval::assets::{Assets, DecodedImage};

use super::Uploaded;

/// Pages of the layout a document may have before its pictures are kept by [`Residency`] instead of all at once: the
/// layers of the sprite texture (the default of [`crate::Engine::atlas_pages`]), 64 MiB each. Measured on tdd2
/// (docs/engine/memory.md): one frame draws from at most 3 of its 20 pages, so 3 layers grow to 4 at once; with the
/// soft copies and the table of what each tick draws, 3 layers show a soft picture in 1 of 241 frames of playback and 6
/// in none, both at the speed of a document held whole.
pub const ATLAS_PAGES: u32 = 4;

/// Whether the pictures of `assets` are kept by [`Residency`]: their layout has more than `budget` pages.
pub fn on_demand(assets: &Assets, budget: u32) -> bool {
    assets.pages > budget
}

/// Which picture of the document an atlas place is: what a frame's records name (a page and the corner of a rectangle)
/// to the index of the image laid out there. Drawing cel tiles are not pictures of the document and are not in it.
#[derive(Default)]
pub struct PlaceIndex {
    pictures: std::collections::HashMap<u64, u32>,
}

impl PlaceIndex {
    pub fn new(assets: &Assets) -> PlaceIndex {
        PlaceIndex { pictures: assets.atlas.iter().enumerate().filter(|(_, entry)| entry.valid).map(|(index, entry)| (super::place(entry.layer, entry.x, entry.y), index as u32)).collect() }
    }
}

/// The drawing cels of a document's layout: which cel each tile slot belongs to, which pages each cel's tiles lie on,
/// and which cels have tiles on each page. Shared by the stage and resident GPU exports so both page drawing cels in
/// and out on demand within a bounded GPU texture.
#[derive(Default)]
pub struct CelIndex {
    /// The slot of each tile (`Assets::drawing`) by its atlas place.
    slots: HashMap<u64, u32>,
    /// The cel key each slot belongs to (`usize::MAX`: none).
    owner: Vec<usize>,
    /// The pages of each cel, ascending.
    pages: HashMap<usize, Vec<u32>>,
    /// The cels with tiles on each page.
    on_page: HashMap<u32, Vec<usize>>,
    /// The slots of each cel's tiles, every display level.
    slots_of: HashMap<usize, Vec<u32>>,
}

impl CelIndex {
    pub fn new(assets: &Assets) -> CelIndex {
        let mut index = CelIndex { slots: HashMap::new(), owner: vec![usize::MAX; assets.drawing.len()], pages: HashMap::new(), on_page: HashMap::new(), slots_of: HashMap::new() };
        for (slot, entry) in assets.drawing.iter().enumerate().filter(|(_, entry)| entry.valid) {
            index.slots.insert(super::place(entry.layer, entry.x, entry.y), slot as u32);
        }
        for (&cel, (_, tile_slots)) in &assets.cels {
            let mut pages: Vec<u32> = Vec::new();
            let mut slots: Vec<u32> = Vec::new();
            for &slot in tile_slots.iter().flatten() {
                if let Some(owner) = index.owner.get_mut(slot as usize) {
                    *owner = cel;
                }
                slots.push(slot);
                if let Some(entry) = assets.drawing.get(slot as usize).filter(|entry| entry.valid) {
                    pages.push(entry.layer);
                }
            }
            pages.sort_unstable();
            pages.dedup();
            for &page in &pages {
                index.on_page.entry(page).or_default().push(cel);
            }
            index.pages.insert(cel, pages);
            index.slots_of.insert(cel, slots);
        }
        index
    }

    /// The drawing cels whose published tiles `list` draws, ascending (live cel tiles sit past `assets.pages` and are not in `slots`).
    pub fn of(&self, list: &DrawList) -> Vec<usize> {
        let mut cels: Vec<usize> = Vec::new();
        let mut last = usize::MAX;
        for prim in &list.prims {
            if prim.kind & 255 != K_IMAGE || prim.kind & F_DRAWING == 0 {
                continue;
            }
            let Some(&slot) = self.slots.get(&super::record_place(prim.b[2], prim.c[0], prim.c[1])) else { continue };
            let cel = self.owner[slot as usize];
            if cel != usize::MAX && cel != last && !cels.contains(&cel) {
                cels.push(cel);
            }
            last = cel;
        }
        cels.sort_unstable();
        cels
    }

    /// The layout pages that hold tiles of `cel`, ascending.
    pub fn pages_of(&self, cel: usize) -> &[u32] {
        self.pages.get(&cel).map(Vec::as_slice).unwrap_or_default()
    }

    /// The drawing cels that have at least one tile on `page`.
    pub fn on_page(&self, page: u32) -> &[usize] {
        self.on_page.get(&page).map(Vec::as_slice).unwrap_or_default()
    }

    /// The atlas slots of `cel`, across every display level.
    pub fn slots_of(&self, cel: usize) -> &[u32] {
        self.slots_of.get(&cel).map(Vec::as_slice).unwrap_or_default()
    }

    /// Whether every valid tile slot of `cel` is currently uploaded in `uploaded`.
    pub fn all_uploaded(&self, assets: &Assets, uploaded: &Uploaded, cel: usize) -> bool {
        self.slots_of(cel).iter().all(|&slot| assets.drawing.get(slot as usize).is_none_or(|entry| !entry.valid || uploaded.has(entry)))
    }
}

/// The pictures (indices into the document's images) `list` draws, in ascending order: its images and backgrounds, the
/// pictures of the blocks its chunks hold (`DrawList::block_pictures`), not the drawing cels' tiles (those are tracked by [`CelIndex`]).
pub fn pictures_of(list: &DrawList, index: &PlaceIndex) -> Vec<u32> {
    let mut pictures: Vec<u32> = Vec::new();
    let mut last = u32::MAX;
    for prim in &list.prims {
        let (layer, u, v) = match prim.kind & 255 {
            K_IMAGE if prim.kind & F_DRAWING == 0 => (prim.b[2], prim.c[0], prim.c[1]),
            K_BG_IMAGE => (prim.a[2], prim.c[0], prim.c[1]),
            _ => continue,
        };
        let Some(&picture) = index.pictures.get(&super::record_place(layer, u, v)) else { continue };
        // Records of one picture follow each other: most repeat the one before them.
        if picture != last && !pictures.contains(&picture) {
            pictures.push(picture);
        }
        last = picture;
    }
    for (page, x, y) in super::block_places(list) {
        if let Some(&picture) = index.pictures.get(&super::place(page, x, y))
            && !pictures.contains(&picture)
        {
            pictures.push(picture);
        }
    }
    pictures.sort_unstable();
    pictures
}

/// The pictures (indices into the document's images) laid out on `page`.
pub fn images_on(assets: &Assets, page: u32) -> Vec<usize> {
    assets.atlas.iter().enumerate().filter(|(_, entry)| entry.valid && entry.layer == page).map(|(index, _)| index).collect()
}

/// Whether the pixels of `image` have a place to go: a soft copy always has one, and a picture or drawing cel tile
/// needs its page to have a layer. Rows or tiles whose page has none are not written: they would be missing or land
/// in another page when the page is given a layer again.
pub fn has_place(residency: &Residency, assets: &Assets, image: &DecodedImage) -> bool {
    if image.soft {
        return true;
    }
    let entry = if image.drawing { assets.drawing.get(image.index as usize) } else { assets.atlas.get(image.index as usize) };
    entry.filter(|entry| entry.valid).is_some_and(|entry| residency.layer_of(entry.layer).is_some())
}

/// The pages that hold drawing cel tiles: they are decoded with the document and never leave.
pub fn drawing_pages(assets: &Assets) -> HashSet<u32> {
    assets.drawing.iter().filter(|entry| entry.valid).map(|entry| entry.layer).collect()
}

#[derive(Clone, Debug)]
struct Page {
    /// The layer of the sprite texture the page is in.
    layer: Option<u32>,
    /// When a frame last showed it.
    used: u64,
    /// Never leaves (drawing cels, live drawing slots).
    pinned: bool,
    /// Ticks from the one on show to the next that draws from it, where the document's table of what each tick draws
    /// says ([`Residency::set_next_use`]); `u32::MAX` for a page nothing near needs.
    next: u32,
}

impl Default for Page {
    fn default() -> Page {
        Page { layer: None, used: 0, pinned: false, next: u32::MAX }
    }
}

/// What [`Residency::acquire`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Acquired {
    /// The page already had a layer.
    Resident(u32),
    /// The page was given `layer`, which `evicted` held until now: its pictures are gone from it.
    Given { layer: u32, evicted: Option<u32> },
    /// Every layer is held by a page that may not leave.
    Full,
}

/// The pages of a layout that are in the sprite texture, and in which layer.
#[derive(Debug)]
pub struct Residency {
    /// Layers of the sprite texture.
    layers: u32,
    pages: Vec<Page>,
    free: Vec<u32>,
    clock: u64,
    /// Pages of the frame on show: nothing else's loading takes them.
    hold: Vec<u32>,
    /// Layers kept for the views that are not the frame on show (thumbnails), made when one first needs one: the frame on show
    /// and the ticks loaded ahead of it never take a page's place in them, and views never take a place of theirs
    /// ([`Residency::acquire_spare`]).
    pool: Vec<u32>,
    /// The assets ([`Assets::id`]) whose drawing cels' pages were last handed out to be kept for good ([`Residency::drawing_pins`]).
    drawing_of: u64,
    /// Pages given a layer, and pages that left for another, since the layout was laid out.
    pub loads: u64,
    pub evictions: u64,
}

impl Residency {
    /// A layout of `pages` pages (the live drawing pages included) and a texture of `budget` layers.
    pub fn new(pages: u32, budget: u32) -> Residency {
        Residency { layers: budget, pages: vec![Page::default(); pages as usize], free: (0..budget).rev().collect(), clock: 0, hold: Vec::new(), pool: Vec::new(), drawing_of: 0, loads: 0, evictions: 0 }
    }

    /// Layers the sprite texture needs now (at least two are allocated: the texture is an array, [D11](../../../docs/engine/decisions/0011-array-textures-two-layers.md)).
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// The layout has `pages` pages now (it only grows: images are appended).
    pub fn extend(&mut self, pages: u32) {
        if self.pages.len() < pages as usize {
            self.pages.resize(pages as usize, Page::default());
        }
    }

    /// The layout gained document pages before the live ones: the `count` live pages that began at page `from` now begin at
    /// `to` (greater), with the layers they hold and their pins. The pages they leave have no layer.
    pub fn move_pages(&mut self, from: u32, to: u32, count: u32) {
        let (from, to, count) = (from as usize, to as usize, count as usize);
        if to <= from || count == 0 {
            return;
        }
        if self.pages.len() < to + count {
            self.pages.resize(to + count, Page::default());
        }
        for k in (0..count).rev() {
            self.pages[to + k] = std::mem::take(&mut self.pages[from + k]);
        }
    }

    /// The layout gained document pages (`before` pages became `pages`) and live ones (`held` became `live`) between two syncs:
    /// the `held` live pages keep their layers and pins at their new place, and the live pages gained, which sit at
    /// `pages + held..pages + live`, are returned: they are to be given a layer for good. The drawing cels' pages are
    /// [`Residency::drawing_pins`]'s, asked after this (the pages the live ones left are document pages now).
    pub fn append_pages(&mut self, before: u32, pages: u32, held: u32, live: u32) -> Vec<u32> {
        self.extend(pages + live);
        self.move_pages(before, pages, held);
        (pages + held..pages + live).collect()
    }

    /// The pages of `assets` that hold slots of drawing cels and are not kept for good yet, ascending: the stage gives each a layer
    /// for good (`Stage::pin_page`: [`Residency::acquire`], then [`Residency::pin`]) after every change of the layout, whatever the
    /// change. A cel's tiles are decoded once, when it is placed, and nothing asks for them again ([`pictures_of`] names pictures
    /// alone), so a page holding some must never be without a layer nor leave: its slots would draw what the layer holds for another
    /// page. And a cel can be placed on any page, with or without the layout gaining one: in the slots of a cel given back, on the
    /// last page's shelf, or in the strip an earlier page left beside a large picture (`styk_eval::assets` packs pictures and slots
    /// together). The pages are looked through once per assets: the stage syncs its atlas every frame, and assets it saw last cost
    /// nothing. Every page of `assets` must be one of the residency's.
    pub fn drawing_pins(&mut self, assets: &Assets) -> Vec<u32> {
        if assets.id() != 0 && assets.id() == self.drawing_of {
            return Vec::new();
        }
        self.drawing_of = assets.id();
        let holding = drawing_pages(assets);
        debug_assert!(holding.iter().all(|&page| (page as usize) < self.pages.len()), "a drawing page beyond the residency's");
        let mut pins: Vec<u32> = holding.into_iter().filter(|&page| self.pages.get(page as usize).is_some_and(|held| !held.pinned)).collect();
        pins.sort_unstable();
        pins
    }

    pub fn layer_of(&self, page: u32) -> Option<u32> {
        self.pages.get(page as usize).and_then(|page| page.layer)
    }

    /// How many pages are in the texture.
    pub fn resident(&self) -> usize {
        self.pages.iter().filter(|page| page.layer.is_some()).count()
    }

    /// Tells the residency when each page is next needed, in ticks from the one on show (pages not named are not needed
    /// soon): a page is given the layer of the page whose next use is the farthest, and, of the pages nothing near
    /// needs, of the least recently shown.
    pub fn set_next_use(&mut self, uses: &std::collections::HashMap<u32, u32>) {
        for (index, page) in self.pages.iter_mut().enumerate() {
            page.next = uses.get(&(index as u32)).copied().unwrap_or(u32::MAX);
        }
    }

    /// Stamps `pages` as shown now.
    pub fn touch(&mut self, pages: &[u32]) {
        self.clock += 1;
        for &page in pages {
            if let Some(page) = self.pages.get_mut(page as usize) {
                page.used = self.clock;
            }
        }
    }

    /// The pages of the frame on show.
    pub fn hold(&mut self, pages: &[u32]) {
        self.hold.clear();
        self.hold.extend_from_slice(pages);
    }

    /// Keeps `page` for good once it has a layer.
    pub fn pin(&mut self, page: u32) {
        if let Some(page) = self.pages.get_mut(page as usize) {
            page.pinned = true;
        }
    }

    /// Gives `page` a layer: a free one, else the one of the least recently shown page that is not pinned, held or in
    /// `protect`, else (with `grow`) a new one, which the texture must be given ([`Residency::layers`]).
    pub fn acquire(&mut self, page: u32, protect: &[u32], grow: bool) -> Acquired {
        let Some(slot) = self.pages.get(page as usize) else { return Acquired::Full };
        if let Some(layer) = slot.layer {
            return Acquired::Resident(layer);
        }
        let (layer, evicted) = if let Some(layer) = self.free.pop() {
            (layer, None)
        } else if let Some(victim) = self
            .pages
            .iter()
            .enumerate()
            .filter(|(index, page)| page.layer.is_some_and(|layer| !self.pool.contains(&layer)) && !page.pinned && !protect.contains(&(*index as u32)) && !self.hold.contains(&(*index as u32)))
            .max_by(|(_, a), (_, b)| a.next.cmp(&b.next).then(b.used.cmp(&a.used)))
            .map(|(index, _)| index)
        {
            let layer = self.pages[victim].layer.take().expect("a resident page has a layer");
            self.evictions += 1;
            (layer, Some(victim as u32))
        } else if grow {
            self.layers += 1;
            (self.layers - 1, None)
        } else {
            return Acquired::Full;
        };
        let slot = &mut self.pages[page as usize];
        slot.layer = Some(layer);
        slot.used = self.clock;
        self.loads += 1;
        Acquired::Given { layer, evicted }
    }
}

impl Residency {
    /// Gives `page` a layer for a view that is not the frame on show: a free one (which the frame's loads may take back like any
    /// other page's: it is not the pool's), else a pool layer, that of the least recently used page that is not in `keep` (the pages
    /// **every picture of the view draws** are on, those already in the texture too: a view's own pages never take each other's
    /// place) and not on show, else (with `grow`) a new pool layer, which the texture must be given ([`Residency::layers`]). A page
    /// that is in the texture already, in any layer, is not moved. The pool only ever has as many layers as the most pages one view
    /// needed at once, so it always has room for the view being loaded, and what the frame on show holds is never touched.
    pub fn acquire_spare(&mut self, page: u32, keep: &[u32], grow: bool) -> Acquired {
        let Some(slot) = self.pages.get(page as usize) else { return Acquired::Full };
        if let Some(layer) = slot.layer {
            return Acquired::Resident(layer);
        }
        if let Some(layer) = self.free.pop() {
            let slot = &mut self.pages[page as usize];
            slot.layer = Some(layer);
            slot.used = self.clock;
            self.loads += 1;
            return Acquired::Given { layer, evicted: None };
        }
        let held = |layer: u32| self.pages.iter().position(|page| page.layer == Some(layer)).map(|index| index as u32);
        let choice = self
            .pool
            .iter()
            .map(|&layer| (layer, held(layer)))
            .filter(|(_, held)| held.is_none_or(|held| !keep.contains(&held) && !self.hold.contains(&held) && !self.pages[held as usize].pinned))
            .min_by_key(|(_, held)| held.map_or(0, |held| self.pages[held as usize].used + 1));
        let (layer, evicted) = match choice {
            Some(choice) => choice,
            None if grow => {
                self.layers += 1;
                self.pool.push(self.layers - 1);
                (self.layers - 1, None)
            }
            None => return Acquired::Full,
        };
        if let Some(old) = evicted {
            self.pages[old as usize].layer = None;
            self.evictions += 1;
        }
        let slot = &mut self.pages[page as usize];
        slot.layer = Some(layer);
        slot.used = self.clock;
        self.loads += 1;
        Acquired::Given { layer, evicted }
    }

    /// How many layers the pool has.
    pub fn pool_layers(&self) -> u32 {
        self.pool.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn given(acquired: Acquired) -> (u32, Option<u32>) {
        match acquired {
            Acquired::Given { layer, evicted } => (layer, evicted),
            other => panic!("expected a new layer, got {other:?}"),
        }
    }

    #[test]
    fn pages_take_free_layers_then_the_least_recently_shown_leaves() {
        let mut residency = Residency::new(10, 2);
        assert_eq!(residency.layers(), 2);
        residency.touch(&[0]);
        let first = given(residency.acquire(0, &[], false));
        residency.touch(&[1]);
        let second = given(residency.acquire(1, &[], false));
        assert_eq!((first.1, second.1), (None, None));
        assert_ne!(first.0, second.0);
        assert!(first.0 < 2 && second.0 < 2, "the layers are 0 and 1");
        // Page 0 was shown before page 1: it leaves for page 2, and takes its layer's place.
        residency.touch(&[2]);
        let third = given(residency.acquire(2, &[], false));
        assert_eq!(third, (first.0, Some(0)));
        assert_eq!(residency.layer_of(0), None);
        assert_eq!(residency.layer_of(2), Some(first.0));
        assert_eq!(residency.resident(), 2);
        assert_eq!((residency.loads, residency.evictions), (3, 1));
    }

    #[test]
    fn live_pages_keep_their_layers_when_document_pages_are_added_before_them() {
        // Two document pages, a live page (2) holding layer 1; a third document page arrives and the live page becomes page 3.
        let mut residency = Residency::new(3, 3);
        let (document, _) = given(residency.acquire(0, &[], false));
        let (live, _) = given(residency.acquire(2, &[], false));
        residency.pin(2);
        residency.extend(4);
        residency.move_pages(2, 3, 1);
        assert_eq!(residency.layer_of(3), Some(live), "the live page kept its layer");
        assert_eq!(residency.layer_of(2), None, "the page it left has none");
        assert_eq!(residency.layer_of(0), Some(document));
        // It is still pinned: no page takes its layer.
        residency.touch(&[1]);
        let (layer, evicted) = given(residency.acquire(1, &[], false));
        assert_ne!(layer, live);
        assert_eq!(evicted, None);
        let (other, evicted) = given(residency.acquire(2, &[], false));
        assert_ne!(other, live);
        assert!(evicted.is_none() || evicted == Some(0) || evicted == Some(1));
    }

    /// The stage's sync of an appended layout: every page `append_pages` returns is given a layer for good, as `Stage::pin_page` does.
    fn pin_all(residency: &mut Residency, pins: &[u32]) {
        for &page in pins {
            given(residency.acquire(page, &[], true));
            residency.pin(page);
        }
    }

    #[test]
    fn a_live_page_gained_with_document_pages_is_given_a_layer_and_the_held_ones_keep_theirs() {
        // (document pages before, after, live pages held, live pages after, pool layers): a blank exposure's first stroke
        // (a page gained, live pages held), a publication and a live update between two syncs at the four-page edge of the
        // atlas, and a large document with many pool layers.
        for (before, pages, held, live, pool) in [(1, 2, 1, 2, 0), (4, 5, 1, 2, 0), (4, 6, 2, 4, 3), (20, 23, 1, 2, 12), (3, 4, 3, 5, 6)] {
            let mut residency = Residency::new(before + held, 4);
            let drawing: Vec<u32> = (0..before).filter(|page| page % 2 == 0).collect();
            // The sync before: the cels' pages and the live pages pinned.
            for &page in drawing.iter().chain(&(before..before + held).collect::<Vec<_>>()) {
                given(residency.acquire(page, &[], true));
                residency.pin(page);
            }
            // A view of other pages loaded beside them uses the pool.
            for k in 0..pool {
                let page = 1 + 2 * (k % (before / 2).max(1));
                residency.acquire_spare(page, &[], true);
            }
            let held_layers: Vec<Option<u32>> = (0..held).map(|k| residency.layer_of(before + k)).collect();
            assert!(held_layers.iter().all(Option::is_some));
            let drawing_layers: Vec<Option<u32>> = drawing.iter().map(|&page| residency.layer_of(page)).collect();
            let held_pool = residency.pool_layers();

            // The publication's new cel is on the first page it gained.
            let mut drawing = drawing;
            drawing.push(before);
            let gained = residency.append_pages(before, pages, held, live);
            assert_eq!(gained, (pages + held..pages + live).collect::<Vec<_>>(), "{:?}", (before, pages, held, live, pool));
            let mut cels = Assets::default();
            cels.pages = pages;
            cels.drawing = drawing.iter().map(|&layer| styk_eval::assets::AtlasEntry { layer, x: 2, y: 2, w: 64, h: 64, source_w: 64, source_h: 64, valid: true }).collect();
            // Asked after the live pages moved: the page the first live one left is a document page holding the new cel.
            let pins: Vec<u32> = residency.drawing_pins(&cels).into_iter().chain(gained).collect();
            let expected: Vec<u32> = std::iter::once(before).chain(pages + held..pages + live).collect();
            assert_eq!(pins, expected, "{:?}", (before, pages, held, live, pool));
            for k in 0..held {
                assert_eq!(residency.layer_of(pages + k), held_layers[k as usize], "held live page {k} moved with its layer: {:?}", (before, pages, held, live, pool));
            }
            for page in pages + held..pages + live {
                assert!(pins.contains(&page), "the live page {page} gained is to be given a layer: {:?}", (before, pages, held, live, pool));
            }
            pin_all(&mut residency, &pins);
            let mut layers = Vec::new();
            for page in drawing.iter().copied().chain(pages..pages + live) {
                let layer = residency.layer_of(page).unwrap_or_else(|| panic!("page {page} has no layer: {:?}", (before, pages, held, live, pool)));
                assert!(!layers.contains(&layer), "page {page} shares layer {layer}: {:?}", (before, pages, held, live, pool));
                layers.push(layer);
            }
            assert_eq!(residency.pool_layers(), held_pool, "the pool is not touched");
            // The drawing pages that had layers kept them.
            for (page, layer) in drawing.iter().zip(drawing_layers) {
                if layer.is_some() {
                    assert_eq!(residency.layer_of(*page), layer);
                }
            }
        }
    }

    /// The drawing fixture with `pictures` (pixel sizes) as its images and `cel` as its drawing cel (none: no cel).
    fn document(pictures: &[(u32, u32)], cel: Option<&std::sync::Arc<styk_eval::doc::DrawingTiles>>) -> styk_eval::doc::Document {
        let png = |(w, h): (u32, u32)| -> std::sync::Arc<[u8]> {
            let mut bytes = Vec::new();
            image::GrayImage::new(w, h).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
            bytes.into()
        };
        let mut doc = styk_eval::open(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/drawlist/drawing-cel.json")).unwrap();
        doc.images = pictures.iter().map(|&size| styk_eval::doc::ImageData { bytes: png(size), color_key: None }).collect();
        for figure in &mut doc.figures {
            for image in std::sync::Arc::make_mut(figure).images.iter_mut().filter(|image| image.tiles.is_some()) {
                image.tiles = cel.cloned();
            }
        }
        doc
    }

    /// A page that a drawing cel's slots are placed on gets a layer for good, whether the layout keeps its page count or gains pages:
    /// a cel's tiles are decoded once, when it is placed, and nothing asks for them again, so a page holding some must never be without a
    /// layer or leave. Four 4K pictures take a page each, a fifth picture fills page 4: the slots of a cel placed after them go into the
    /// strip page 0 left beside its picture, a page no cel was on when the stage laid the texture out.
    #[test]
    fn every_page_a_cel_is_placed_on_later_is_given_a_layer_for_good() {
        let tile = |x: i32| -> (i32, i32, std::sync::Arc<[u8]>) {
            let mut bytes = Vec::new();
            image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 30, 30, 255])).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
            (x, 0, bytes.into())
        };
        let tiles = vec![tile(0), tile(1)];
        let levels = styk_eval::drawing::level_tiles(&tiles);
        let cel = std::sync::Arc::new(styk_eval::doc::DrawingTiles::new([0.0; 2], 1.0, None, tiles, levels));
        let (wide, full) = ((3840, 2160), (4094, 4094));
        let first = Assets::build(&document(&[wide; 4], None));
        let before = first.extended(&document(&[wide, wide, wide, wide, full], None));
        assert_eq!(before.pages, 5);
        assert!(on_demand(&before, ATLAS_PAGES), "the stage keeps this document's pages a few at a time");
        for grew in [false, true] {
            // The stage lays the texture out (`sync_atlas_resident`): no cel yet, so no page is kept for good.
            let mut residency = Residency::new(before.pages, ATLAS_PAGES);
            assert!(drawing_pages(&before).is_empty());
            let pins = residency.drawing_pins(&before);
            pin_all(&mut residency, &pins);
            // Frames show every page in turn: page 0 is shown first and leaves for page 4.
            for page in 0..before.pages {
                residency.touch(&[page]);
                residency.acquire(page, &[], false);
            }
            assert_eq!(residency.layer_of(0), None, "page 0 has left");
            // A cel is placed (with another full page of pictures in the grew case): its slots go into the strip beside page 0's picture.
            let pictures: &[(u32, u32)] = if grew { &[wide, wide, wide, wide, full, full] } else { &[wide, wide, wide, wide, full] };
            let after = before.extended(&document(pictures, Some(&cel)));
            assert_eq!(after.pages, if grew { 6 } else { 5 }, "grew: {grew}");
            let holding = drawing_pages(&after);
            assert!(holding.contains(&0), "grew {grew}: the cel's slots are on page 0: {holding:?}");
            if grew {
                residency.extend(after.pages);
            }
            let pins = residency.drawing_pins(&after);
            pin_all(&mut residency, &pins);
            for &page in &holding {
                assert!(residency.layer_of(page).is_some(), "grew {grew}: page {page} holds a cel's slots and has no layer");
                assert!(residency.pages[page as usize].pinned, "grew {grew}: page {page} holds a cel's slots and may leave");
            }
            // The pictures of every other page come and go; the cel's pages keep their layers.
            let kept: Vec<Option<u32>> = holding.iter().map(|&page| residency.layer_of(page)).collect();
            for round in 0..3 {
                for page in (0..after.pages).filter(|page| !holding.contains(page)) {
                    residency.touch(&[page]);
                    residency.acquire(page, &[], round == 2);
                }
            }
            assert_eq!(holding.iter().map(|&page| residency.layer_of(page)).collect::<Vec<_>>(), kept, "grew {grew}");
            // The same assets again (every frame syncs the atlas): nothing more to give.
            assert!(residency.drawing_pins(&after).is_empty());
        }
    }

    #[test]
    fn the_pictures_of_a_list_are_those_its_image_and_background_records_name() {
        use styk_eval::assets::AtlasEntry;
        let mut assets = Assets::default();
        for (layer, x) in [(1, 1), (1, 600), (2, 1), (5, 1)] {
            assets.atlas.push(AtlasEntry { layer, x, y: 1, w: 500, h: 500, source_w: 500, source_h: 500, valid: true });
        }
        let index = PlaceIndex::new(&assets);
        let prim = |kind: u32, entry: usize| {
            let layer = assets.atlas[entry].layer as f32;
            styk_draw::Prim { kind, group: 0, color: 0, paint: 0, a: [0.0, 0.0, layer, 0.0], b: [0.0, 0.0, layer, 0.0], c: assets.atlas[entry].uv() }
        };
        let list = DrawList { prims: vec![prim(K_IMAGE, 3), prim(K_IMAGE, 3), prim(K_BG_IMAGE, 2), prim(K_IMAGE | F_DRAWING, 0), prim(K_IMAGE, 1), prim(0, 0), prim(K_IMAGE, 3)], ..Default::default() };
        assert_eq!(pictures_of(&list, &index), vec![1, 2, 3]);
        // A face (styk-draw `F_FACE`) names its whole picture in `c`, as any image does: that picture is drawn.
        let faces = DrawList { prims: vec![prim(K_IMAGE | styk_draw::F_FACE, 0), prim(K_IMAGE | styk_draw::F_FACE | styk_draw::F_TINT, 0), prim(K_IMAGE, 1)], ..Default::default() };
        assert_eq!(pictures_of(&faces, &index), vec![0, 1]);
    }

    /// A list of one chunk of blocks whose cells hold blocks 1 and 3 of a palette of three: block 1 shows the picture at
    /// `entries[0]`, block 2 (in no cell) `entries[1]`, block 3 has no picture.
    fn blocks_list(assets: &Assets) -> DrawList {
        use styk_draw::{BlockRow, Blocks};
        let row = |entry: Option<usize>| {
            let place = entry.map(|e| &assets.atlas[e]);
            BlockRow { page: place.map_or(u32::MAX, |p| p.layer), x: place.map_or(0, |p| p.x), y: place.map_or(0, |p| p.y), side: 16, mean: [0.5; 4], tint: [1.0; 3], frame: 0 }
        };
        let paints: Vec<[f32; 4]> = [row(Some(0)), row(Some(1)), row(None)].iter().flat_map(BlockRow::rows).collect();
        let mut cells = [0u16; styk_draw::BLOCK_CELLS];
        cells[0] = 1;
        cells[77] = 3;
        let fields = Blocks { o: [0.0; 2], u: [1024.0, 0.0], v: [0.0, 1024.0], at: [0.0; 2], chunk: 0, palette: 0, count: 3, mean_below: 2.0 };
        DrawList { prims: vec![fields.record(0, u32::MAX, 0)], paints, blocks: vec![std::sync::Arc::new(cells).into()], ..Default::default() }
    }

    #[test]
    fn the_pictures_a_list_draws_include_the_blocks_its_chunks_hold() {
        use styk_eval::assets::AtlasEntry;
        let mut assets = Assets::default();
        for (layer, x) in [(6, 1), (7, 1)] {
            assets.atlas.push(AtlasEntry { layer, x, y: 1, w: 16, h: 64, source_w: 16, source_h: 64, valid: true });
        }
        let index = PlaceIndex::new(&assets);
        let list = blocks_list(&assets);
        assert_eq!(pictures_of(&list, &index), vec![0], "block 1's picture; block 2 is in no cell and block 3 has none");
        // Residency keeps the page of a block's picture: a frame of blocks asks for it like any picture.
        let mut uploaded = super::super::Uploaded::default();
        assert!(uploaded.lacks(&list), "block 1's picture is not in the atlas yet");
        let decoded = DecodedImage { index: 0, drawing: false, soft: false, width: 16, height: 64, rgba: Vec::new(), placement: 0 };
        assert!(uploaded.record(&assets, &decoded));
        assert!(!uploaded.lacks(&list), "once it is, nothing is missing: a block without a picture draws its mean colour and is not waited for");
    }

    #[test]
    fn cel_index_finds_published_cels_and_ignores_live_tiles() {
        use styk_eval::assets::AtlasEntry;
        let cel = std::sync::Arc::new(styk_eval::doc::DrawingTiles::new([0.0; 2], 1.0, None, Vec::new(), vec![vec![(0, 0), (1, 0)]]));
        let mut assets = Assets::default();
        assets.pages = 3;
        assets.drawing.push(AtlasEntry { layer: 1, x: 2, y: 2, w: 64, h: 64, source_w: 64, source_h: 64, valid: true });
        assets.drawing.push(AtlasEntry { layer: 2, x: 70, y: 2, w: 64, h: 64, source_w: 64, source_h: 64, valid: true });
        assets.cels.insert(cel.key(), (cel.clone(), vec![vec![0, 1]]));

        let index = CelIndex::new(&assets);
        assert_eq!(index.pages_of(cel.key()), &[1, 2]);
        assert_eq!(index.on_page(1), &[cel.key()]);
        assert_eq!(index.on_page(2), &[cel.key()]);
        let live_entry = AtlasEntry { layer: 3, x: 2, y: 2, w: 64, h: 64, source_w: 64, source_h: 64, valid: true };
        let tile_prim = |entry: AtlasEntry| styk_draw::Prim { kind: K_IMAGE | F_DRAWING, group: 0, color: 0, paint: 0, a: [0.0; 4], b: [0.0, 0.0, entry.layer as f32, 0.0], c: entry.uv() };
        let list = DrawList { prims: vec![tile_prim(assets.drawing[0]), tile_prim(live_entry)], ..Default::default() };
        assert_eq!(index.of(&list), vec![cel.key()]);

        let mut uploaded = Uploaded::default();
        assert!(!index.all_uploaded(&assets, &uploaded, cel.key()));
        uploaded.mark(1, 2, 2);
        assert!(!index.all_uploaded(&assets, &uploaded, cel.key()));
        uploaded.mark(2, 70, 2);
        assert!(index.all_uploaded(&assets, &uploaded, cel.key()));
        uploaded.forget_page(1);
        assert!(!index.all_uploaded(&assets, &uploaded, cel.key()));
    }

    #[test]
    fn pixels_of_a_picture_whose_page_has_no_layer_have_no_place() {
        use styk_eval::assets::AtlasEntry;
        let mut assets = Assets::default();
        assets.atlas.push(AtlasEntry { layer: 1, x: 1, y: 1, w: 8, h: 8, source_w: 8, source_h: 8, valid: true });
        assets.drawing.push(AtlasEntry { layer: 1, x: 2, y: 2, w: 64, h: 64, source_w: 64, source_h: 64, valid: true });
        let image = |soft: bool, drawing: bool| DecodedImage { index: 0, drawing, soft, width: 10, height: 10, rgba: Vec::new(), placement: 0 };
        let mut residency = Residency::new(4, 1);
        assert!(!has_place(&residency, &assets, &image(false, false)), "its page has no layer yet");
        assert!(has_place(&residency, &assets, &image(true, false)), "a soft copy always has a place");
        assert!(!has_place(&residency, &assets, &image(false, true)), "a drawing tile needs its page to have a layer");
        given(residency.acquire(1, &[], false));
        assert!(has_place(&residency, &assets, &image(false, false)));
        assert!(has_place(&residency, &assets, &image(false, true)));
        // Another page takes the only layer: neither the picture nor the drawing tile has one again.
        given(residency.acquire(2, &[], false));
        assert!(!has_place(&residency, &assets, &image(false, false)));
        assert!(!has_place(&residency, &assets, &image(false, true)));
    }

    #[test]
    fn the_page_needed_farthest_in_the_future_leaves_first() {
        let mut residency = Residency::new(10, 3);
        for page in 0..3 {
            residency.touch(&[page]);
            given(residency.acquire(page, &[], false));
        }
        // Page 0 was shown longest ago, but it is the next needed; page 2 is needed last; page 1 not at all soon.
        residency.set_next_use(&[(0, 2), (2, 40), (5, 3)].into_iter().collect());
        assert_eq!(given(residency.acquire(5, &[], false)).1, Some(1), "pages nothing near needs go first");
        assert_eq!(given(residency.acquire(6, &[], false)).1, Some(2), "then the one needed last, though it was shown most recently");
        assert_eq!(residency.layer_of(0).is_some() && residency.layer_of(5).is_some(), true, "the pages needed soon stay");
    }

    #[test]
    fn a_live_page_takes_a_layer_when_the_budget_is_full_and_keeps_it() {
        // Four document pages and a live page (page 4); two layers, both held by document pages.
        let mut residency = Residency::new(5, 2);
        residency.touch(&[0]);
        given(residency.acquire(0, &[], false));
        residency.touch(&[1]);
        given(residency.acquire(1, &[], false));
        // The first stroke: the live page is given a layer for good, the document page shown longest ago gives its layer up.
        let (live_layer, evicted) = given(residency.acquire(4, &[], true));
        residency.pin(4);
        assert_eq!(evicted, Some(0));
        assert_eq!(residency.layer_of(0), None);
        // Document pages come and go; the live page never leaves.
        residency.touch(&[2]);
        assert_eq!(given(residency.acquire(2, &[], false)).1, Some(1));
        assert_eq!(residency.acquire(3, &[2], false), Acquired::Full, "nothing may leave: the live page is pinned, the frame needs page 2");
        // A frame that needs both makes the texture grow (once) instead of taking the live page's layer.
        assert_eq!(residency.acquire(3, &[2], true), Acquired::Given { layer: 2, evicted: None });
        assert_eq!(residency.layers(), 3);
        assert_eq!(residency.layer_of(4), Some(live_layer), "the live page kept its layer");
    }

    #[test]
    fn views_that_are_not_the_frame_load_in_a_pool_of_their_own_the_frame_never_takes_from() {
        let mut residency = Residency::new(10, 2);
        for page in 0..2 {
            residency.touch(&[page]);
            given(residency.acquire(page, &[], false));
        }
        // The frame on show holds both layers: nothing is spare, and a view of page 5 gets a layer of its own, once.
        residency.hold(&[0, 1]);
        assert_eq!(residency.acquire(5, &[], false), Acquired::Full);
        let first = given(residency.acquire_spare(5, &[5], true));
        assert_eq!((first.0, first.1, residency.layers(), residency.pool_layers()), (2, None, 3, 1));
        // The next view's page takes that layer: it is not in the pool's keep, so page 5 leaves, and the texture does not grow.
        let second = given(residency.acquire_spare(6, &[6], true));
        assert_eq!((second.0, second.1, residency.layers()), (2, Some(5), 3));
        assert_eq!(residency.layer_of(5), None);
        // A page already in the texture is not moved, whichever layer it is in.
        assert_eq!(residency.acquire_spare(0, &[0], true), Acquired::Resident(residency.layer_of(0).unwrap()));
        // A view of two pages not in the texture needs two layers at once: the pool grows to that and stops.
        given(residency.acquire_spare(7, &[7, 8], true));
        given(residency.acquire_spare(8, &[7, 8], true));
        assert_eq!((residency.layers(), residency.pool_layers()), (4, 2));
        assert_eq!(residency.acquire_spare(9, &[7, 8, 9], false), Acquired::Full, "without growth a view whose layers are all kept is refused");
        // The frame's own loads never take a pool layer, even with nothing else to give.
        residency.hold(&[]);
        assert_eq!(residency.acquire(3, &[0, 1], false), Acquired::Full);
        // Neither does a view take the page of the frame on show, when the frame moves onto one in the pool.
        residency.hold(&[8]);
        given(residency.acquire_spare(9, &[9], true));
        assert!(residency.layer_of(8).is_some(), "the frame holds page 8");
    }

    #[test]
    fn a_view_never_takes_a_page_of_its_own_from_a_pool_layer() {
        let mut residency = Residency::new(20, 2);
        for page in 0..2 {
            residency.touch(&[page]);
            given(residency.acquire(page, &[], false));
        }
        residency.hold(&[0, 1]);
        // A first view loads page 11 into a pool of one layer.
        assert_eq!(given(residency.acquire_spare(11, &[11], true)).0, 2);
        // A view that draws pages 11 and 14 asks for page 14 with both in `keep`, as the pages of every picture it draws: page 11 stays,
        // the pool grows to two, and both pages are there however often it asks again.
        let keep = [11, 14];
        assert_eq!(given(residency.acquire_spare(14, &keep, true)).1, None);
        assert_eq!((residency.layers(), residency.pool_layers()), (4, 2));
        for _ in 0..3 {
            assert!(matches!(residency.acquire_spare(11, &keep, true), Acquired::Resident(_)));
            assert!(matches!(residency.acquire_spare(14, &keep, true), Acquired::Resident(_)));
        }
        assert!(residency.layer_of(11).is_some() && residency.layer_of(14).is_some(), "the view has both pages at once");
        // With only the page it lacks in `keep`, page 11 would have been taken for page 14, and back again, for ever.
        let mut swapped = Residency::new(20, 2);
        for page in 0..2 {
            swapped.touch(&[page]);
            given(swapped.acquire(page, &[], false));
        }
        swapped.hold(&[0, 1]);
        given(swapped.acquire_spare(11, &[11], true));
        assert_eq!(given(swapped.acquire_spare(14, &[14], true)).1, Some(11), "what the fix prevents");
    }

    #[test]
    fn a_free_layer_is_used_before_the_pool_grows_and_the_frame_takes_it_back_like_any_page() {
        let mut residency = Residency::new(10, 4);
        for page in 0..3 {
            residency.touch(&[page]);
            given(residency.acquire(page, &[], false));
        }
        residency.hold(&[0, 1, 2]);
        // Three of four layers are in use: a view's page takes the fourth and the texture does not grow.
        residency.touch(&[5]);
        let view = given(residency.acquire_spare(5, &[5], true));
        assert_eq!((view.1, residency.layers(), residency.pool_layers()), (None, 4, 0));
        // The frame needs a page of its own: with the layers full, the view's page is the one that leaves (it is the least recently shown).
        residency.touch(&[0, 1, 2]);
        assert_eq!(given(residency.acquire(7, &[], false)), (view.0, Some(5)));
        // A second view needing two pages with no free layer makes the pool.
        let layers = residency.layers();
        given(residency.acquire_spare(8, &[8, 9], true));
        given(residency.acquire_spare(9, &[8, 9], true));
        assert_eq!((residency.layers(), residency.pool_layers()), (layers + 2, 2));
    }

    #[test]
    fn a_page_the_frame_needs_never_leaves() {
        let mut residency = Residency::new(10, 2);
        residency.touch(&[0]);
        given(residency.acquire(0, &[], false));
        residency.touch(&[1]);
        given(residency.acquire(1, &[], false));
        // Page 0 is the older, but the frame needs it: page 1 leaves.
        assert_eq!(given(residency.acquire(2, &[0], false)).1, Some(1));
        // Both layers are protected: nothing leaves, and the texture grows only when it may.
        assert_eq!(residency.acquire(3, &[0, 2], false), Acquired::Full);
        assert_eq!(residency.acquire(3, &[0, 2], true), Acquired::Given { layer: 2, evicted: None });
        assert_eq!(residency.layers(), 3);
    }

    #[test]
    fn pinned_and_held_pages_stay() {
        let mut residency = Residency::new(10, 2);
        given(residency.acquire(0, &[], false));
        residency.pin(0);
        given(residency.acquire(1, &[], false));
        residency.hold(&[1]);
        assert_eq!(residency.acquire(2, &[], false), Acquired::Full);
        residency.hold(&[]);
        assert_eq!(given(residency.acquire(2, &[], false)).1, Some(1));
    }

    #[test]
    fn a_resident_page_is_not_given_another_layer() {
        let mut residency = Residency::new(4, 2);
        let (layer, _) = given(residency.acquire(0, &[], false));
        assert_eq!(residency.acquire(0, &[], false), Acquired::Resident(layer));
        assert_eq!(residency.loads, 1);
    }

    #[test]
    fn the_layout_grows_without_losing_a_layer() {
        let mut residency = Residency::new(2, 2);
        let (layer, _) = given(residency.acquire(1, &[], false));
        residency.extend(5);
        assert_eq!(residency.layer_of(1), Some(layer));
        given(residency.acquire(4, &[], false));
    }
}
