//! Build's fills on the canvas: picking the fill under a press and the paint bucket (`polygonClick`, the Edit joints press
//! and the canvas menu's fill pick in `src/app.mjs`). The geometry is the engine's (`styk_edit::fill`: `enclosed_regions`,
//! `region_at`, `fill_at`), which the desktop app calls too; what is here is the bound instance's evaluated outline read
//! the way the interface's geometry reads it (its drawn segments in the figure's order, its fills in painter order), and
//! the fill made from a region: the session's `addPolygon`, one history entry, then selected.

use std::sync::Arc;

use crate::answers;
use crate::documents::Documents;
use crate::engine::geometry::{Item, ItemKind, Scene, ITEM_CULLED};
use crate::engine::{Obj, Value};
use crate::i18n::Msg;
use styk_edit::fill::{self, FillPolygon, Point, Stroke};

use super::{Builder, Outcome};

fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut out = Obj::new();
    for (key, value) in pairs { out.set(key, value.clone()); }
    Value::object(out)
}

fn point(p: [f64; 2]) -> Point {
    Point { x: p[0], y: p[1] }
}

/// The measured primitives of the object at `slot`, in the order the interface's geometry takes them
/// (`styk_eval::geometry::interface::pack_groups_with`).
fn items(scene: &Scene, slot: usize) -> Vec<&Item> {
    if scene.spanned() { scene.measured_of(slot).map(|items| items.iter().collect()).unwrap_or_default() } else { scene.measured_items().filter(|item| item.slot as usize == slot).collect() }
}

/// The interface geometry's rows of `slot` (`g.segments`): its drawn segments, in the order of their place in the figure.
fn rows(scene: &Scene, slot: usize) -> Vec<&Item> {
    let mut rows: Vec<&Item> = items(scene, slot).into_iter().filter(|item| !matches!(item.kind, ItemKind::Poly | ItemKind::Mesh)).collect();
    rows.sort_by_key(|item| item.index);
    rows
}

/// The bound instance's evaluated outline, as `styk_edit::fill` reads it.
struct Outline {
    /// Each row's drawn points (empty for a straight one) beside what the stroke needs.
    strokes: Vec<(Vec<Point>, f64, f64, Point, Point, bool, f64)>,
    /// Each fill's outline, depth, alpha, whether it is culled, and its index among the figure's fills.
    fills: Vec<(Vec<Point>, f64, f64, bool, u32)>,
    /// Each row's colour (`g.segments[i].rgb`).
    colors: Vec<[u8; 3]>,
}

impl Outline {
    fn of(scene: &Scene, slot: usize) -> Option<Outline> {
        let figure = scene.figure_for(slot)?;
        let rows = rows(scene, slot);
        let strokes = rows.iter().filter_map(|item| {
            let segment = figure.segments.get(item.index as usize)?;
            let points: Vec<Point> = scene.points_of(item).iter().copied().map(point).collect();
            Some((points, f64::from(segment.parent), f64::from(segment.id), point(item.start), point(item.end), segment.visible, f64::from(segment.prim as u8)))
        }).collect();
        let fills = items(scene, slot).into_iter().filter(|item| item.kind == ItemKind::Poly)
            .map(|item| (scene.points_of(item).iter().copied().map(point).collect(), item.z, item.alpha, item.flags & ITEM_CULLED != 0, item.index)).collect();
        Some(Outline { strokes, fills, colors: rows.iter().map(|item| item.rgb).collect() })
    }

    fn strokes(&self) -> Vec<Stroke<'_>> {
        self.strokes.iter().map(|(points, start_id, end_id, start, end, visible, primitive_code)| Stroke {
            start_id: *start_id, end_id: *end_id, start: *start, end: *end, points: (!points.is_empty()).then_some(points.as_slice()), visible: *visible, primitive_code: *primitive_code,
        }).collect()
    }

    /// The fill under `at`, by its index among the figure's fills.
    fn fill_at(&self, at: [f64; 2]) -> Option<u32> {
        let polygons: Vec<FillPolygon<'_>> = self.fills.iter().map(|(points, z, alpha, culled, _)| FillPolygon { points, z: *z, alpha: *alpha, culled: *culled }).collect();
        fill::fill_at(&polygons, point(at)).map(|found| self.fills[found].4)
    }
}

impl Builder {
    /// The bound instance's outline in the frame on show.
    fn outline(&self, documents: &mut Documents) -> Option<Outline> {
        let uid = self.bound_uid()?;
        let document = documents.active()?.id();
        let shown: Arc<styk_edit::ShownScene> = documents.shown_scene(document)?;
        let slot = shown.scene.objects.iter().position(|object| object.uid == uid && object.resolved)?;
        Outline::of(&shown.scene, slot)
    }

    /// `pickFigureFill`: the bound instance's topmost fill under `at` (document units), by its index among the figure's fills.
    pub fn fill_at(&self, documents: &mut Documents, at: [f64; 2]) -> Option<u32> {
        self.outline(documents)?.fill_at(at)
    }

    /// Selects the bound instance's fill `index` (a fill row of Structure, a press on a fill).
    pub(super) fn choose_fill(&mut self, index: u32, documents: &mut Documents, session: &mut answers::Session) -> Result<(), Msg> {
        let uid = self.instance(documents)?;
        self.call(documents, "selectPolygon", &[Value::Num(f64::from(uid)), Value::Num(f64::from(index))], session)?;
        self.selected_fill = Some(index as usize);
        Ok(())
    }

    /// The paint bucket (`polygonClick` with Shift): a fill under `at` is selected; else the smallest closed region of the
    /// figure's outline under it becomes a fill in the selected part's colour, selected. No closed region there says so.
    pub(super) fn bucket(&mut self, at: [f64; 2], documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        if let Some(existing) = self.fill_at(documents, at) {
            self.cancel_drafts();
            return self.choose_fill(existing, documents, session);
        }
        let region = self.region_at(documents, at).ok_or_else(|| Msg::new("app.noClosedRegionHereCloseTheOutlineAt"))?;
        self.fill_region(region, documents, session, outcome)
    }

    /// The smallest closed region of the bound instance's outline under `at`: its handles in order and its colour (the row of
    /// the selected joint, else the first row's, else dark grey).
    fn region_at(&self, documents: &mut Documents, at: [f64; 2]) -> Option<(Vec<f64>, [u8; 3])> {
        let joint = documents.active().and_then(|document| document.view().ok()).map_or(-1, |view| view.selection.joint);
        let outline = self.outline(documents)?;
        let regions = fill::enclosed_regions(&outline.strokes());
        let region = regions.get(fill::region_at(&regions, point(at))?)?;
        let rgb = usize::try_from(joint).ok().and_then(|joint| outline.colors.get(joint)).or(outline.colors.first()).copied().unwrap_or([43, 43, 43]);
        Some((region.ids.clone(), rgb))
    }

    fn fill_region(&mut self, (ids, rgb): (Vec<f64>, [u8; 3]), documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        self.cancel_drafts();
        let uid = self.instance(documents)?;
        let color = Value::nums(&[f64::from(rgb[0]), f64::from(rgb[1]), f64::from(rgb[2])]);
        let added = self.call(documents, "addPolygon", &[Value::nums(&ids), obj(&[("color", color)])], session)?;
        outcome.edited = true;
        outcome.notice = Some(Msg::new("app.fillAdded"));
        // The new fill is selected, found by its id among the figure's fills.
        let id = added.get("polyfill_id").and_then(Value::as_f64);
        let fills = self.bound.as_ref().and_then(|bound| bound.type_id).and_then(|type_id| documents.active()?.records().ok().and_then(|records| super::definition(records, type_id)))
            .and_then(|figure| figure.get("polyfills").and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>())).unwrap_or_default();
        let index = id.and_then(|id| fills.iter().position(|fill| fill.get("polyfill_id").and_then(Value::as_f64) == Some(id))).or_else(|| fills.len().checked_sub(1));
        if let Some(index) = index {
            self.call(documents, "selectPolygon", &[Value::Num(f64::from(uid)), Value::Num(index as f64)], session)?;
            self.selected_fill = Some(index);
        }
        Ok(())
    }

    /// A press with the Polygon tool that found no joint and no draft open: the fill under it is selected; else, on a phone
    /// where a Shift-press is a reach, the closed region under it is filled; else it says to choose a joint.
    pub(super) fn polygon_miss(&mut self, at: [f64; 2], documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        if let Some(existing) = self.fill_at(documents, at) { return self.choose_fill(existing, documents, session); }
        match self.region_at(documents, at) {
            Some(region) => self.fill_region(region, documents, session, outcome),
            None => Err(Msg::new("app.chooseAFigureJointToBeginAPolygon")),
        }
    }
}
