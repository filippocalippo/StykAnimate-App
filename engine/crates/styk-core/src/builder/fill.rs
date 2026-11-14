//! Build's fills on the canvas: picking the fill under a press and the paint bucket (`polygonClick`, the Edit joints press
//! and the canvas menu's fill pick in `src/app.mjs`, over `src/builder-fill.mjs`). The geometry is the engine's
//! (`styk_eval::picking`: `fill_shapes`, `pick_fill`, `fill_edges`, `enclosed_regions`, `bucket_region`), read from the bound
//! instance's frame on show; the fill is the session's `addPolygon`, one history entry, then selected.

use std::sync::Arc;

use crate::answers;
use crate::documents::Documents;
use crate::engine::{picking, Obj, Value};
use crate::i18n::Msg;

use super::{Builder, Outcome};

fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut out = Obj::new();
    for (key, value) in pairs { out.set(key, value.clone()); }
    Value::object(out)
}

impl Builder {
    /// The frame on show and the bound instance's place in it.
    fn bound_scene(&self, documents: &mut Documents) -> Option<(Arc<styk_edit::ShownScene>, usize)> {
        let uid = self.bound_uid()?;
        let document = documents.active()?.id();
        let shown = documents.shown_scene(document)?;
        let slot = shown.scene.objects.iter().position(|object| object.uid == uid && object.resolved)?;
        Some((shown, slot))
    }

    /// `pickFigureFill`: the bound instance's topmost fill under `at` (document units), by its index among the figure's fills.
    pub fn fill_at(&self, documents: &mut Documents, at: [f64; 2]) -> Option<u32> {
        let (shown, slot) = self.bound_scene(documents)?;
        picking::pick_fill(&picking::fill_shapes(&shown.scene, slot), at)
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
    fn region_at(&self, documents: &mut Documents, at: [f64; 2]) -> Option<(Vec<u32>, [u8; 3])> {
        let joint = documents.active().and_then(|document| document.view().ok()).map_or(-1, |view| view.selection.joint);
        let (shown, slot) = self.bound_scene(documents)?;
        let regions = picking::enclosed_regions(&picking::fill_edges(&shown.scene, slot));
        let region = picking::bucket_region(&regions, at)?;
        let rgb = usize::try_from(joint).ok().and_then(|joint| picking::row_rgb(&shown.scene, slot, joint)).or_else(|| picking::row_rgb(&shown.scene, slot, 0)).unwrap_or([43, 43, 43]);
        Some((region.ids.clone(), rgb))
    }

    fn fill_region(&mut self, (ids, rgb): (Vec<u32>, [u8; 3]), documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        self.cancel_drafts();
        let uid = self.instance(documents)?;
        let handles: Vec<f64> = ids.iter().map(|id| f64::from(*id)).collect();
        let color = Value::nums(&[f64::from(rgb[0]), f64::from(rgb[1]), f64::from(rgb[2])]);
        let added = self.call(documents, "addPolygon", &[Value::nums(&handles), obj(&[("color", color)])], session)?;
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
