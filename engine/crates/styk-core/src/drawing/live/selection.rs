//! Selection gestures and asynchronous commands on the existing Live cel worker.
//! Selection never calls the DR-008 paint-layer fallback. It can only affect the visible, unlocked,
//! already painted cel explicitly selected by the user. Leaving that cel invalidates every pending gesture.

use super::{DocumentId, Documents, FingerDraw, Live, Mapping, Msg, Outcome, Request, Stroke, Target};
use crate::drawing::mapping::{apply, IDENTITY};
use crate::drawing::pixels::{self, Action, Edit, Overlay, Point, Pose, Query, Region, Selection};
use crate::drawing::studio::{SelectShape, Studio, Tool};
use crate::drawing::Stage;
use styk_drawing::mask::{Combine, ellipse_points, rect_points};
use styk_services::input::{InputEvent, Modifiers, Phase, Tool as Device};

#[derive(Clone)]
struct Anchor {
    document: DocumentId,
    lineage: u64,
    revision: u64,
    target: Target,
}

impl Anchor {
    fn current(&self, stage: &Stage, documents: &Documents) -> bool {
        !stage.playing && !stage.space_held && self.target.tick == stage.tick.floor()
            && matches!(&stage.layer, Some((layer, true)) if layer == &self.target.layer)
            && documents.active().is_some_and(|doc| doc.id() == self.document && doc.lineage() == self.lineage
                && doc.view().is_ok_and(|view| view.revision == self.revision))
    }

    fn mapping(&self, stage: &Stage) -> Mapping {
        let v = &stage.viewport;
        let dpr = v.dpr.max(1e-6);
        Mapping {
            window_origin: (v.origin[0] * dpr, v.origin[1] * dpr),
            window_scale: (1. / dpr, 1. / dpr),
            camera: stage.view.matrix(stage.canvas, None),
            pixel_matrix: self.target.matrix,
            ..Default::default()
        }
    }
}

struct Drag {
    pointer: u32,
    device: Device,
    start: Point,
    last: Point,
    path: Vec<Point>,
    shape: SelectShape,
    combine: Combine,
    translate: Option<Pose>,
    options: (f64, f64, f64),
}

impl Drag {
    fn points(&self) -> Vec<Point> {
        match self.shape {
            SelectShape::Lasso => self.path.clone(),
            SelectShape::Rectangle => rect_points(self.start, self.last),
            SelectShape::Ellipse => ellipse_points(self.start, self.last, 96),
            SelectShape::Wand => Vec::new(),
        }
    }
}

pub(super) struct PixelState {
    anchor: Option<Anchor>,
    chosen: Option<Selection>,
    pose: Pose,
    token: u64,
    pending: Option<u64>,
    drag: Option<Drag>,
    nearest: bool,
    pasting: bool,
    combine: Combine,
}

impl Default for PixelState {
    fn default() -> Self {
        Self {
            anchor: None, chosen: None, pose: Pose::default(), token: 0, pending: None,
            drag: None, nearest: false, pasting: false, combine: Combine::Replace,
        }
    }
}

impl PixelState {
    pub(super) fn finish_drag(&mut self) {
        if let Some(pose) = self.drag.take().and_then(|drag| drag.translate) { self.pose = pose; }
    }

    pub(super) fn busy(&self) -> bool { self.drag.is_some() || self.pending.is_some() }
    pub(super) fn drawing(&self) -> bool { self.drag.is_some() }

    pub(super) fn answered(&mut self, token: u64, result: styk_drawing::Result<Option<Selection>>, out: &mut Outcome) {
        if self.pending != Some(token) { return; }
        self.pending = None;
        match result {
            Ok(selection) => {
                self.token = token;
                self.chosen = selection;
                self.pose = Pose::default();
                if self.chosen.is_none() { self.anchor = None; }
            }
            Err(error) => out.notices.push(Msg::new(error.key)),
        }
    }
}

fn first() -> Msg { Msg::new("errors.drawingController.selectPixelsWithTheLassoFirst") }
fn wait() -> Msg { Msg::new("errors.editorSessions.finishTheCurrentOperationFirst") }
fn refused() -> Msg { Msg::new("errors.drawingController.theDrawingWorkerFailed") }

impl Live {
    pub(crate) fn selection_overlay(&self, stage: &Stage, documents: &Documents) -> Option<Overlay> {
        let state = &self.pixels;
        let anchor = state.anchor.as_ref().filter(|a| a.current(stage, documents))?;
        let mapping = anchor.mapping(stage);
        let mut matrix = IDENTITY;
        let mut lines = if let Some(drag) = state.drag.as_ref().filter(|d| d.translate.is_none()) {
            pixels::contour(&drag.points())
        } else if let Some(chosen) = &state.chosen {
            matrix = state.pose.matrix(&chosen.mask);
            chosen.outline.clone()
        } else { Vec::new() };
        let project = |x, y| {
            let at = apply(&matrix, x, y);
            let world = apply(&mapping.pixel_matrix, at.0, at.1);
            apply(&mapping.camera, world.0, world.1)
        };
        for line in &mut lines {
            let (x, y) = project(line[0], line[1]);
            let (u, v) = project(line[2], line[3]);
            *line = [x, y, u, v];
        }
        lines.retain(|line| line.iter().all(|v| v.is_finite() && v.abs() < 1e9));
        let picture = state.chosen.as_ref().and_then(|chosen| {
            if state.drag.as_ref().is_some_and(|drag| drag.translate.is_none()) { return None; }
            let image = chosen.clip.clone()?;
            let mask = &chosen.mask;
            let (x, y) = (mask.x as f64, mask.y as f64);
            let (ox, oy) = project(x, y);
            let (ux, uy) = project(x + mask.width as f64, y);
            let (vx, vy) = project(x, y + mask.height as f64);
            let axes = [ox, oy, ux - ox, uy - oy, vx - ox, vy - oy];
            axes.iter().all(|v| v.is_finite() && v.abs() < 1e9).then_some(pixels::Picture { image, axes })
        });
        Some(Overlay {
            picture, pasting: state.pasting,
            token: state.token, ready: state.chosen.is_some(), pending: state.busy(), lines, pose: state.pose,
            nearest: state.nearest, combine: state.combine,
        })
    }

    pub(crate) fn clipboard_token(&self) -> Option<u64> { self.clipboard.as_ref().map(|(id, _)| *id) }
    pub(crate) fn pasting(&self) -> bool { self.pixels.pasting }
    pub(crate) fn has_mask(&self) -> bool { self.pixels.chosen.is_some() }
    pub(crate) fn has_anchor(&self) -> bool { self.pixels.anchor.is_some() }
    pub(crate) fn deselect(&mut self) { self.pixels = PixelState::default(); }

    fn lock_selection(&mut self, stage: &Stage, documents: &Documents, studio: &Studio, allow_empty: bool) -> Result<(), Msg> {
        if self.busy() { return Err(wait()); }
        if self.pixels.anchor.as_ref().is_some_and(|a| a.current(stage, documents)) { return Ok(()); }
        self.deselect();
        if stage.playing || stage.space_held { return Err(wait()); }
        let Some((layer, true)) = &stage.layer else { return Err(Msg::new("errors.editorDrawing.chooseADrawingLayer")) };
        let doc = documents.active().ok_or_else(first)?;
        let revision = doc.view().map_err(|_| wait())?.revision;
        let target = Self::target(documents, layer, stage.tick.floor(), studio.new_ppu(), self.seed)?;
        if target.created && !allow_empty { return Err(Msg::new("errors.drawingController.paintADrawingBeforeSelectingItsPixels")); }
        self.load_cel(doc.id(), &target)?;
        self.pixels.anchor = Some(Anchor { document: doc.id(), lineage: doc.lineage(), revision, target });
        Ok(())
    }

    fn mask_request(&mut self, region: Region, combine: Combine) -> Result<(), Msg> {
        let prior = self.pixels.chosen.as_ref().filter(|_| combine != Combine::Replace).map(|s| s.mask.clone());
        let token = self.next_gesture;
        self.next_gesture += 1;
        let request = Request::SelectPixels { token, query: Query { region, combine, prior } };
        if !self.loaded.as_ref().is_some_and(|loaded| loaded.worker.send(request)) { return Err(refused()); }
        self.pixels.pending = Some(token);
        Ok(())
    }

    fn apply_mask(&mut self, stage: &Stage, edit: Edit, label: &'static str) -> Result<(), Msg> {
        let state = &self.pixels;
        let anchor = state.anchor.as_ref().ok_or_else(first)?;
        let mask = state.chosen.as_ref().ok_or_else(first)?.mask.clone();
        let id = self.next_gesture;
        self.next_gesture += 1;
        let request = Request::EditPixels { id, mask, edit };
        let loaded = self.loaded.as_ref().filter(|item| item.document == anchor.document && item.cel == anchor.target.cel).ok_or_else(first)?;
        if !loaded.worker.send(request) { return Err(refused()); }
        let mapping = anchor.mapping(stage);
        self.ending.push_back(Stroke {
            id, document: anchor.document, target: anchor.target.clone(), erase: false,
            mapping, flips: Vec::new(), label,
        });
        self.deselect();
        Ok(())
    }

    pub(crate) fn select_action(&mut self, token: Option<u64>, action: Action, stage: &Stage, documents: &Documents, studio: &Studio) -> Result<(), Msg> {
        if action == Action::Paste {
            if self.pixels.pasting || self.pixels.pose != Pose::default() { return Err(wait()); }
            let Some((_, clip)) = self.clipboard.as_ref().filter(|(id, _)| token == Some(*id)) else { return Ok(()) };
            let clip = clip.clone();
            self.lock_selection(stage, documents, studio, true)?;
            self.pixels.chosen = Some(clip);
            self.pixels.token = self.next_gesture;
            self.next_gesture += 1;
            self.pixels.pasting = true;
            self.pixels.pose = Pose::default();
            return Ok(());
        }
        if token.is_some_and(|token| token != self.pixels.token) { return Ok(()); }
        if action == Action::Deselect { self.deselect(); return Ok(()); }
        if (self.pixels.pasting || self.pixels.pose != Pose::default())
            && matches!(action, Action::All | Action::Invert | Action::Fill | Action::Delete | Action::Cut | Action::Copy | Action::Filter(_)) {
            return Err(wait());
        }
        self.lock_selection(stage, documents, studio, false)?;
        if action == Action::All { return self.mask_request(Region::All, Combine::Replace); }
        if !self.has_mask() { return Err(first()); }
        let state = &mut self.pixels;
        match action {
            Action::All | Action::Deselect | Action::Paste => {}
            Action::Filter(filter) => return self.apply_mask(stage, Edit::Filter(filter), "Filter pixels"),
            Action::Copy | Action::Cut => {
                let chosen = state.chosen.as_ref().filter(|s| s.clip.is_some()).ok_or_else(first)?.clone();
                if action == Action::Cut {
                    self.apply_mask(stage, Edit::Transform { pose: Pose::default(), nearest: true, remove: true }, "Cut pixels")?;
                }
                self.clipboard = Some((self.next_gesture, chosen));
                self.next_gesture += 1;
            }
            Action::Apply if state.pasting => {
                let source = state.chosen.as_ref().and_then(|s| s.clip.clone()).ok_or_else(first)?;
                let edit = Edit::Paste { source, pose: state.pose, nearest: state.nearest };
                return self.apply_mask(stage, edit, "Paste pixels");
            }
            Action::Invert => {
                let prior = state.chosen.as_ref().ok_or_else(first)?.mask.clone();
                return self.mask_request(Region::Invert(prior), Combine::Replace);
            }
            Action::Fill => {
                let [r, g, b] = studio.color().map(f64::from);
                return self.apply_mask(stage, Edit::Fill([r, g, b, (studio.tip_for(false).opacity * 255.).round()]), "Fill selection");
            }
            Action::Apply | Action::Delete => {
                let remove = action == Action::Delete;
                let edit = Edit::Transform { pose: state.pose, nearest: state.nearest, remove };
                return self.apply_mask(stage, edit, if remove { "Delete pixels" } else { "Transform pixels" });
            }
            Action::X(x) if x.is_finite() => state.pose.x = x.clamp(-65536., 65536.),
            Action::Y(y) if y.is_finite() => state.pose.y = y.clamp(-65536., 65536.),
            Action::Scale(scale) if scale.is_finite() => state.pose.scale_delta = scale.clamp(1., 1600.) - 100.,
            Action::Angle(angle) if angle.is_finite() => state.pose.angle = angle.clamp(-360., 360.),
            Action::FlipX => state.pose.flip_x = !state.pose.flip_x,
            Action::FlipY => state.pose.flip_y = !state.pose.flip_y,
            Action::Reset => state.pose = Pose::default(),
            Action::Nearest(on) => state.nearest = on,
            Action::Combine(mode) => state.combine = mode,
            _ => {}
        }
        Ok(())
    }

    /// Start and finish are identified by pointer id, not queue position. A cancelled gesture leaves both the
    /// previous mask and its tentative transform unchanged. No pixel edit is submitted by a drag.
    pub(crate) fn selection_input(
        &mut self, events: &[InputEvent], stage: &Stage, documents: &Documents, studio: &Studio, finger: FingerDraw,
    ) -> Result<(), Msg> {
        for event in events {
            self.input.observe_contact(event);
            let sample = match event {
                InputEvent::Sample(sample) if sample.phase == Phase::Hover => continue,
                InputEvent::Sample(sample) => sample,
                InputEvent::Interrupted { pointer, .. } => {
                    if self.pixels.drag.as_ref().is_some_and(|drag| drag.pointer == *pointer) {
                        self.pixels.finish_drag();
                    }
                    continue;
                }
                InputEvent::Overflowed { .. } => {
                    self.pixels.finish_drag();
                    continue;
                }
            };
            if let Some(drag) = &self.pixels.drag
                && (drag.pointer != sample.pointer || drag.device != sample.tool)
            {
                // Yield an in-progress finger drag to multitouch; a palm never cancels a pen gesture.
                if sample.phase == Phase::Down && drag.device == Device::Touch { self.pixels.finish_drag(); }
                continue;
            }
            if sample.phase == Phase::Down {
                if !self.input.admitted(sample, finger) { continue; }
                let v = &stage.viewport;
                let dpr = v.dpr.max(1e-6);
                if !(v.origin[0] * dpr..(v.origin[0] + v.size[0]) * dpr).contains(&sample.x)
                    || !(v.origin[1] * dpr..(v.origin[1] + v.size[1]) * dpr).contains(&sample.y) { continue; }
                self.lock_selection(stage, documents, studio, false)?;
            } else if self.pixels.drag.is_none() {
                continue;
            }
            let Some(anchor) = self.pixels.anchor.as_ref().filter(|a| a.current(stage, documents)) else {
                self.deselect();
                return Err(Msg::new("errors.drawingController.theSelectionBelongsToAnotherDrawing"));
            };
            let Some(at) = anchor.mapping(stage).cel_point((false, false), (sample.x, sample.y))
                .filter(|p| p.0.is_finite() && p.1.is_finite()) else {
                self.pixels.finish_drag();
                return Err(Msg::new("errors.drawingModel.setANonzeroDrawingScaleBeforePainting"));
            };
            if sample.phase == Phase::Down {
                let translating = studio.tool() == Tool::Transform || self.pixels.pasting;
                if translating && self.pixels.chosen.is_none() { return Err(first()); }
                let combine = if sample.modifiers.contains(Modifiers::SHIFT) { Combine::Add }
                    else if sample.modifiers.contains(Modifiers::ALT) { Combine::Subtract } else { self.pixels.combine };
                self.pixels.drag = Some(Drag {
                    pointer: sample.pointer, device: sample.tool, start: at, last: at, path: vec![at], shape: studio.select_shape(),
                    combine, translate: translating.then_some(self.pixels.pose), options: studio.fill_options(),
                });
                continue;
            }
            let Some(drag) = self.pixels.drag.as_mut() else { continue };
            drag.last = at;
            if let Some(base) = drag.translate {
                self.pixels.pose.x = (base.x + at.0 - drag.start.0).round().clamp(-65536., 65536.);
                self.pixels.pose.y = (base.y + at.1 - drag.start.1).round().clamp(-65536., 65536.);
            } else if drag.shape == SelectShape::Lasso
                && drag.path.last().is_none_or(|p| (p.0 - at.0).hypot(p.1 - at.1) >= 0.5)
            {
                if drag.path.len() >= 2048 {
                    drag.path = drag.path.iter().step_by(2).copied().collect();
                }
                drag.path.push(at);
            }
            if sample.phase != Phase::Up { continue; }
            let Some(drag) = self.pixels.drag.take() else { continue };
            if drag.translate.is_some() { continue; }
            let region = if drag.shape == SelectShape::Wand {
                let (tolerance, gap, expansion) = drag.options;
                Region::Wand { at: drag.start, tolerance, gap, expansion }
            } else {
                let points = drag.points();
                if points.len() < 3 { continue; }
                Region::Path(points)
            };
            self.mask_request(region, drag.combine)?;
        }
        Ok(())
    }
}
