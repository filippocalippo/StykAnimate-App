//! Native cel selection. Pixel-heavy work belongs to the existing drawing worker, never the input thread.
//! The masks, capture, sampling, transforms and tile diffs are the same routines as the web renderer.

use std::sync::Arc;
use styk_drawing::error::{SELECTION_MEMORY, fail};
use styk_drawing::lasso::capture_mask_selection;
pub use styk_drawing::mask::Combine;
pub use styk_drawing::filters::Filter as Adjustment;
use styk_drawing::mask::{self, DenseFlood, Flooded, Mask};
use styk_drawing::tiles::{Alpha, tile_changes, tiles_in_rect};
use styk_drawing::transform::{self, Filter, Matrix};
use styk_drawing::{Rect, Result, TILE_BYTES, TileChange, TileStore};

pub type Point = (f64, f64);
pub type Line = [f64; 4];
pub const MAX_OUTLINE: usize = 256;

/// One dense region at a time; even a malformed pose cannot turn a small drag into a giant allocation.
fn valid(rect: Rect) -> Result<Rect> {
    if rect.width < 1 || rect.height < 1 || rect.width > 65536 || rect.height > 65536
        || rect.width * rect.height > mask::DRAWING_MAX_PIXELS
    {
        return fail(SELECTION_MEMORY);
    }
    Ok(rect)
}

#[derive(Clone, Debug)]
pub enum Region {
    Path(Vec<Point>),
    All,
    Invert(Arc<Mask>),
    Wand { at: Point, tolerance: f64, gap: f64, expansion: f64 },
}

#[derive(Clone, Debug)]
pub struct Query {
    pub region: Region,
    pub combine: Combine,
    pub prior: Option<Arc<Mask>>,
}

#[derive(Clone, Debug)]
pub struct Selection {
    pub mask: Arc<Mask>,
    pub outline: Vec<Line>,
    pub clip: Option<Arc<Clip>>,
}

const CLIP_BYTES: usize = 32 * 1024 * 1024;
const PREVIEW_SIZE: i64 = 256;

/// No TileStore crosses threads: tile alpha caches are mutable. A clipboard keeps only the
/// selected halves, using the same immutable tile pixels as the original cel when possible.
#[derive(Clone, Debug)]
pub struct Clip {
    tiles: Vec<styk_drawing::lasso::Captured>,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

impl Clip {
    fn capture(store: &TileStore, mask: &Mask) -> Result<Option<Arc<Self>>> {
        let budget = store.bytes() + CLIP_BYTES as f64 + (mask.width * mask.height) as f64;
        let (_, mut tiles) = capture_mask_selection(store, mask, budget)?;
        if tiles.is_empty() { return Ok(None); }
        if tiles.len() > CLIP_BYTES / TILE_BYTES { return fail(SELECTION_MEMORY); }
        let longest = mask.width.max(mask.height).max(PREVIEW_SIZE);
        let width = (mask.width * PREVIEW_SIZE / longest).max(1);
        let height = (mask.height * PREVIEW_SIZE / longest).max(1);
        // Accumulate occupied samples into a bounded, alpha-weighted thumbnail. Even a one-pixel
        // stroke in a large selection must remain visible as the person drags the outline.
        let mut sums = vec![[0u64; 4]; (width * height) as usize];
        for tile in &mut tiles {
            tile.remaining = None;
            let tx = i64::from(tile.tx) * styk_drawing::tiles::TILE - mask.x;
            let ty = i64::from(tile.ty) * styk_drawing::tiles::TILE - mask.y;
            for (i, pixel) in tile.pixels.chunks_exact(4).enumerate() {
                if pixel[3] == 0 { continue; }
                let x = tx + i as i64 % styk_drawing::tiles::TILE;
                let y = ty + i as i64 / styk_drawing::tiles::TILE;
                if x < 0 || y < 0 || x >= mask.width || y >= mask.height { continue; }
                let bucket = (y * height / mask.height) * width + x * width / mask.width;
                let sum = &mut sums[bucket as usize];
                let alpha = u64::from(pixel[3]);
                for c in 0..3 { sum[c] += u64::from(pixel[c]) * alpha; }
                sum[3] += alpha;
            }
        }
        let mut rgba = Vec::with_capacity(sums.len() * 4);
        let coverage = (mask.width * mask.height) as f64 / (width * height) as f64;
        for [r, g, b, a] in sums {
            let divisor = a.max(1);
            let alpha = if a == 0 { 0 } else { (a as f64 / coverage).round().clamp(1., 255.) as u8 };
            rgba.extend([(r / divisor) as u8, (g / divisor) as u8, (b / divisor) as u8, alpha]);
        }
        Ok(Some(Arc::new(Self { tiles, width: width as u32, height: height as u32, rgba: rgba.into() })))
    }
}

#[derive(Debug)]
pub struct Picture {
    pub image: Arc<Clip>,
    /// Projected top-left, horizontal and vertical extents in stage coordinates.
    pub axes: [f64; 6],
}


#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub angle: f64,
    /// Percent relative to 100. Storing the delta leaves the default at identity.
    pub scale_delta: f64,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl Pose {
    pub fn matrix(self, mask: &Mask) -> Matrix {
        transform::selection_matrix(
            self.angle, 1. + self.scale_delta / 100.,
            if self.flip_x { -1. } else { 1. }, if self.flip_y { -1. } else { 1. },
            mask.x as f64 + mask.width as f64 * 0.5, mask.y as f64 + mask.height as f64 * 0.5,
            self.x, self.y,
        )
    }
}

pub fn contour(points: &[Point]) -> Vec<Line> {
    let count = points.len().min(MAX_OUTLINE);
    (0..count).map(|i| {
        let a = points[i * points.len() / count];
        let b = points[((i + 1) % count) * points.len() / count];
        [a.0, a.1, b.0, b.1]
    }).collect()
}

fn outline(mask: &Mask, fallback: &[Point]) -> Vec<Line> {
    if fallback.len() >= 3 { return contour(fallback); }
    if let Some(edges) = mask::mask_edges(mask, MAX_OUTLINE) {
        return edges.chunks_exact(4).map(|e| [e[0] as f64, e[1] as f64, e[2] as f64, e[3] as f64]).collect();
    }
    contour(&mask::rect_points((mask.x as f64, mask.y as f64), ((mask.x + mask.width) as f64, (mask.y + mask.height) as f64)))
}

/// Flood, rasterize and combine on the worker. A cancelled operation can discard the result by token.
pub fn query(store: &mut TileStore, request: Query) -> Result<Option<Selection>> {
    let mut fallback = Vec::new();
    let area = match request.region {
        Region::Path(points) => {
            let Some(rect) = mask::lasso_bounds(&points)? else { return Ok(None) };
            valid(rect)?;
            let next = mask::lasso_mask(&points);
            if request.combine == Combine::Replace { fallback = points; }
            Some(next)
        }
        region => {
            let Some(bounds) = store.bounds() else { return Ok(None) };
            let bounds = valid(bounds)?;
            match region {
                Region::All => Some(mask::rect_mask(bounds)),
                Region::Invert(prior) => mask::invert_mask(Some(&prior), bounds)?,
                Region::Wand { at, tolerance, gap, expansion } => {
                    let settings = DenseFlood {
                        x: at.0, y: at.1, color: [0.; 4], tolerance, gap, expansion,
                        bounds, source: None, clip: None,
                    };
                    match mask::flood_dense(store, &settings, true)? {
                        Flooded::Selection(mask) => mask,
                        _ => None,
                    }
                }
                Region::Path(_) => unreachable!(),
            }
        }
    };
    let combined = mask::combine_masks(request.prior.map(|m| (*m).clone()), area, request.combine)?;
    let Some(mask) = combined else { return Ok(None) };
    valid(Rect::new(mask.x, mask.y, mask.width, mask.height))?;
    let clip = Clip::capture(store, &mask)?;
    Ok(Some(Selection { outline: outline(&mask, &fallback), mask: Arc::new(mask), clip }))
}

#[derive(Clone, Debug)]
pub enum Edit {
    Fill([f64; 4]),
    Filter(Adjustment),
    Paste { source: Arc<Clip>, pose: Pose, nearest: bool },
    Transform { pose: Pose, remove: bool, nearest: bool },
}

/// Non-line shapes are sent as at most 129 control vertices. Rasterisation never runs on the input thread.
pub fn filled_shape(store: &mut TileStore, points: &[Point], color: [f64; 4], budget: f64) -> Result<Vec<TileChange>> {
    let Some(bounds) = mask::lasso_bounds(points)? else { return Ok(Vec::new()) };
    let bounds = valid(bounds)?;
    if store.bytes() + (bounds.width * bounds.height) as f64 > budget { return fail(SELECTION_MEMORY); }
    let mask = mask::lasso_mask(points);
    edit(store, &mask, Edit::Fill(color), budget)
}

/// Work on a copy-on-write store. If capture, expansion or sampling fails, the original cel is still byte-identical.
pub fn edit(store: &mut TileStore, mask: &Mask, edit: Edit, budget: f64) -> Result<Vec<TileChange>> {
    valid(Rect::new(mask.x, mask.y, mask.width, mask.height))?;
    let remaining = budget - (mask.width * mask.height) as f64;
    if !remaining.is_finite() || remaining < store.bytes() { return fail(SELECTION_MEMORY); }
    let mut draft = store.clone();
    let changes = match edit {
        Edit::Fill(_) | Edit::Filter(_) => {
            let keys = tiles_in_rect(mask.x, mask.y, mask.width, mask.height);
            if store.bytes() + keys.len() as f64 * (TILE_BYTES * 3) as f64 > remaining { return fail(SELECTION_MEMORY); }
            let before: Vec<_> = keys.iter().map(|&(x, y)| ((x as i32, y as i32), store.get(x, y).map(|tile| tile.pixels.clone()))).collect();
            match edit {
                Edit::Fill(rgba) => mask::fill_mask_tiles(&mut draft, mask, rgba)?,
                Edit::Filter(filter) => {
                    let bounds = Rect::new(mask.x, mask.y, mask.width, mask.height);
                    if matches!(filter, Adjustment::Blur { .. }) &&
                        (mask.width * mask.height) as f64 * 64. + store.bytes() + (keys.len() * TILE_BYTES * 3) as f64 > remaining.min(160. * 1024. * 1024.) {
                        return fail(SELECTION_MEMORY);
                    }
                    styk_drawing::filters::filter_tiles(&mut draft, bounds, filter, Some(mask), None)?;
                }
                _ => unreachable!(),
            }
            tile_changes(&draft, &before)
        }
        Edit::Paste { source, pose, nearest } => {
            let matrix = pose.matrix(mask);
            if matrix.iter().any(|v| !v.is_finite()) { return fail("errors.drawingLasso.invalidLassoCoordinates"); }
            let mut selected = TileStore::new();
            for tile in &source.tiles {
                selected.adopt(i64::from(tile.tx), i64::from(tile.ty), tile.pixels.clone(), Alpha::from(tile.alpha))?;
            }
            let filter = if nearest { Filter::Nearest } else { Filter::Smooth };
            let mut before = styk_drawing::tiles::Before::new();
            transform::transform_tiles(&selected, &matrix, &mut draft, Some(&mut before), filter, remaining)?;
            tile_changes(&draft, before.entries())
        }
        Edit::Transform { pose, remove, nearest } => {
            if !remove && pose == Pose::default() { return Ok(Vec::new()); }
            let matrix = pose.matrix(mask);
            if matrix.iter().any(|v| !v.is_finite()) { return fail("errors.drawingLasso.invalidLassoCoordinates"); }
            let (_, captured) = capture_mask_selection(store, mask, remaining)?;
            let mut selected = TileStore::new();
            for tile in captured {
                selected.adopt(i64::from(tile.tx), i64::from(tile.ty), tile.pixels, Alpha::from(tile.alpha))?;
            }
            if selected.is_empty() { return Ok(Vec::new()); }
            let filter = if nearest { Filter::Nearest } else { Filter::Smooth };
            transform::transform_selected_pixels(&mut draft, &selected, &matrix, remove, filter, remaining)?
        }
    };
    *store = draft;
    Ok(changes)
}


/// Non-destructive floating selection controls. Only Fill, Delete and Apply produce a history entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    All,
    Deselect,
    Invert,
    Fill,
    Delete,
    X(f64),
    Y(f64),
    Angle(f64),
    Scale(f64),
    FlipX,
    FlipY,
    Reset,
    Apply,
    Nearest(bool),
    Combine(Combine),
    Copy,
    Cut,
    Paste,
    Filter(Adjustment),
}

impl Action {
    pub fn from_command(id: crate::commands::CommandId) -> Option<Self> {
        use crate::commands::CommandId::*;
        Some(match id {
            DrawingApply => Self::Apply,
            DrawingSelectAll => Self::All,
            DrawingDeselect => Self::Deselect,
            DrawingInvertSelection => Self::Invert,
            DrawingFillSelection => Self::Fill,
            _ => return None,
        })
    }
}

/// A bounded, projected contour in logical stage coordinates. No tile bytes cross into the UI.
#[derive(Debug)]
pub struct Overlay {
    pub token: u64,
    pub ready: bool,
    pub pasting: bool,
    pub picture: Option<Picture>,
    pub pending: bool,
    pub lines: Vec<Line>,
    pub pose: Pose,
    pub nearest: bool,
    pub combine: Combine,
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_drawing::tiles::apply_tile_changes;

    const BUDGET: f64 = 8. * 1024. * 1024.;

    fn sample() -> TileStore {
        let mut pixels = TileStore::new();
        pixels.write_rect(0, 0, 4, 1, &[200, 0, 0, 255, 200, 0, 0, 255, 0, 0, 0, 0, 0, 0, 250, 255]).unwrap();
        pixels
    }

    fn select(store: &mut TileStore, region: Region) -> Selection {
        query(store, Query { region, combine: Combine::Replace, prior: None }).unwrap().unwrap()
    }

    #[test]
    fn move_crosses_tile_edges_and_roundtrips_as_one_history_delta() {
        let mut store = sample();
        let selection = select(&mut store, Region::Path(mask::rect_points((0., 0.), (2., 1.))));
        let pose = Pose { x: -65., y: 1., ..Default::default() };
        let changes = edit(&mut store, &selection.mask, Edit::Transform { pose, remove: false, nearest: true }, BUDGET).unwrap();
        assert_eq!(store.pixel(-65, 1), [200, 0, 0, 255]);
        assert_eq!(store.pixel(0, 0)[3], 0);
        assert_eq!(store.pixel(3, 0), [0, 0, 250, 255]);
        apply_tile_changes(&mut store, &changes, false).unwrap();
        assert_eq!(store.pixel(0, 0), [200, 0, 0, 255]);
        assert_eq!(store.pixel(-65, 1)[3], 0);
        apply_tile_changes(&mut store, &changes, true).unwrap();
        assert_eq!(store.pixel(-65, 1), [200, 0, 0, 255]);
    }

    #[test]
    fn wand_fill_invert_and_delete_do_not_touch_outside_pixels() {
        let mut store = sample();
        let red = select(&mut store, Region::Wand { at: (0., 0.), tolerance: 0., gap: 0., expansion: 0. });
        edit(&mut store, &red.mask, Edit::Fill([0., 255., 0., 255.]), BUDGET).unwrap();
        assert_eq!(store.pixel(1, 0), [0, 255, 0, 255]);
        assert_eq!(store.pixel(3, 0), [0, 0, 250, 255]);
        let rest = select(&mut store, Region::Invert(red.mask));
        edit(&mut store, &rest.mask, Edit::Transform { pose: Pose::default(), remove: true, nearest: true }, BUDGET).unwrap();
        assert_eq!(store.pixel(3, 0)[3], 0);
        assert_eq!(store.pixel(0, 0), [0, 255, 0, 255]);
    }

    #[test]
    fn filled_shapes_are_dense_inside_their_boundary_and_undo_cleanly() {
        let mut store = TileStore::new();
        let rectangle = mask::rect_points((-3., -3.), (6., 6.));
        let changes = filled_shape(&mut store, &rectangle, [20., 60., 240., 255.], BUDGET).unwrap();
        assert_eq!(store.pixel(2, 2), [20, 60, 240, 255]);
        assert_eq!(store.pixel(6, 6)[3], 0);
        apply_tile_changes(&mut store, &changes, false).unwrap();
        assert!(store.is_empty());
        let ellipse = mask::ellipse_points((0., 0.), (40., 20.), 128);
        filled_shape(&mut store, &ellipse, [10., 240., 50., 255.], BUDGET).unwrap();
        assert_eq!(store.pixel(20, 10), [10, 240, 50, 255]);
        assert_eq!(store.pixel(1, 1)[3], 0);
        assert!(filled_shape(&mut store, &rectangle, [0.; 4], 1.).is_err());
    }

    #[test]
    fn clipboard_survives_cut_and_pastes_transformed_pixels_without_removing_destination() {
        let mut first = sample();
        let selection = select(&mut first, Region::Path(mask::rect_points((0., 0.), (2., 1.))));
        let source = selection.clip.unwrap();
        assert_eq!(&source.rgba[..4], &[200, 0, 0, 255]);
        edit(&mut first, &selection.mask, Edit::Transform { pose: Pose::default(), remove: true, nearest: true }, BUDGET).unwrap();
        assert_eq!(first.pixel(0, 0)[3], 0);
        let mut second = sample();
        let pose = Pose { x: 65., y: -64., ..Default::default() };
        let delta = edit(&mut second, &selection.mask, Edit::Paste { source, pose, nearest: true }, BUDGET).unwrap();
        assert_eq!(second.pixel(65, -64), [200, 0, 0, 255]);
        assert_eq!(second.pixel(0, 0), [200, 0, 0, 255]);
        apply_tile_changes(&mut second, &delta, false).unwrap();
        assert_eq!(second.pixel(65, -64)[3], 0);
        assert_eq!(second.pixel(3, 0), [0, 0, 250, 255]);
    }

    #[test]
    fn masked_filter_undo_and_bounded_sparse_preview() {
        let mut store = sample();
        let selection = select(&mut store, Region::Path(mask::rect_points((0., 0.), (2., 1.))));
        let delta = edit(&mut store, &selection.mask, Edit::Filter(Adjustment::Invert), BUDGET).unwrap();
        assert_eq!(store.pixel(0, 0), [55, 255, 255, 255]);
        assert_eq!(store.pixel(3, 0), [0, 0, 250, 255]);
        apply_tile_changes(&mut store, &delta, false).unwrap();
        assert_eq!(store.pixel(0, 0), [200, 0, 0, 255]);
        let large = select(&mut store, Region::Path(mask::rect_points((0., 0.), (4096., 20.)))).clip.unwrap();
        assert!(large.width <= 256 && large.height <= 256 && large.rgba.len() <= 256 * 256 * 4);
        assert!(large.rgba.chunks_exact(4).any(|p| p[3] > 0));
    }

    #[test]
    fn extreme_paths_and_low_memory_leave_the_cel_unchanged() {
        let mut store = sample();
        let huge = Region::Path(mask::rect_points((0., 0.), (65536., 65536.)));
        assert!(query(&mut store, Query { region: huge, combine: Combine::Replace, prior: None }).is_err());
        let all = select(&mut store, Region::All);
        assert!(edit(&mut store, &all.mask, Edit::Fill([0.; 4]), 8.).is_err());
        assert_eq!(store.pixel(0, 0), [200, 0, 0, 255]);
        assert!(contour(&vec![(0., 0.); MAX_OUTLINE * 8]).len() <= MAX_OUTLINE);
    }
}
