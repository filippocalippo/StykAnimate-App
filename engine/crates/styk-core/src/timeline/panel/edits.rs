//! What the sheet and the cards change: frames and keys, layers and folders, the zoom, Find layers and the folds.
//!
//! Every change to the document is one session command (`layer-timeline.mjs`, `sheet-filmstrip.mjs`,
//! `timeline-menu.mjs` name the same methods). A change that arrives while the document is still hearing about the
//! frame on show (a seek, a layer's selection) waits its turn in a short queue and runs when the session is free:
//! nothing is refused for being busy, and nothing waits on the interface thread.
use super::*;

/// The most edits kept while the document is busy; the oldest go first.
const QUEUE: usize = 8;

use super::super::geometry::ZOOM;

fn object(pairs: &[(&str, Value)]) -> Value {
    let mut out = Obj::new();
    for (key, value) in pairs {
        out.set(key, value.clone());
    }
    Value::object(out)
}
fn strings(ids: &[String]) -> Value {
    Value::array(ids.iter().map(|id| Value::str(id)).collect())
}

impl Display {
    /// The rows on show: Camera and Scene always, then folders and layers, less the layers of folded folders and,
    /// while Find layers has words, the rows whose names do not hold them (a folder stays while a layer in it does).
    pub(super) fn rebuild(&mut self, p: &Projection, filter: &str) {
        let words = filter.trim().to_lowercase();
        let name = |row: &Layer| match &row.name {
            crate::i18n::Label::Plain(text) => text.to_lowercase(),
            crate::i18n::Label::Msg(_) => row.id.to_lowercase(),
        };
        let matches: Vec<bool> = p.rows.iter().map(|row| words.is_empty() || matches!(row.kind, RowKind::Camera | RowKind::Scene) || name(row).contains(&words)).collect();
        let mut keep_folder = std::collections::HashSet::new();
        if !words.is_empty() {
            for (at, parent) in p.parents.iter().enumerate() {
                if let Some(parent) = parent
                    && matches[at]
                {
                    keep_folder.insert(parent.as_str());
                }
            }
        }
        self.rows.clear();
        for (at, row) in p.rows.iter().enumerate() {
            let shown = if row.folder { matches[at] || keep_folder.contains(row.id.as_str()) } else { matches[at] };
            // Find layers opens every folder, as today's view does while it filters.
            let folded = words.is_empty() && p.parents[at].as_ref().is_some_and(|parent| self.collapsed.contains(parent));
            if shown && !folded {
                self.rows.push(at);
            }
        }
        self.index = self.rows.iter().enumerate().map(|(display, &at)| (p.rows[at].id.clone(), display)).collect();
        self.neighbors = vec![(0, 0); self.rows.len()];
        let mut previous = None;
        for (i, &at) in self.rows.iter().enumerate() {
            self.neighbors[i].0 = previous.unwrap_or(i);
            if !p.rows[at].folder {
                previous = Some(i);
            }
        }
        let mut next = None;
        for (i, &at) in self.rows.iter().enumerate().rev() {
            self.neighbors[i].1 = next.unwrap_or(i);
            if !p.rows[at].folder {
                next = Some(i);
            }
        }
        self.stale = false;
    }
}

impl Panel {
    /// Pixels per frame between today's limits, keeping the frame under `anchor` where it is; without one the playhead
    /// stays where it is, or comes to the middle when it was out of view (`layer-timeline.mjs` `setZoom`).
    pub(super) fn zoom(&mut self, tick_width: f64, anchor: Option<f64>) {
        if !tick_width.is_finite() {
            return;
        }
        let g = &mut self.model.geometry;
        let old = g.tick_width;
        let width = (g.width - g.label_width).max(1.);
        let (anchor, center) = match anchor {
            Some(anchor) if anchor.is_finite() => (anchor, (g.scroll_x + anchor) / old),
            _ => {
                let tick = self.model.tick.floor() + 0.5;
                let x = tick * old - g.scroll_x;
                (if (0. ..=width).contains(&x) { x } else { width / 2. }, tick)
            }
        };
        g.tick_width = tick_width.clamp(ZOOM.0, ZOOM.1);
        let (rows, total) = (self.model.row_count, self.model.total);
        g.scroll(center * g.tick_width - anchor, g.scroll_y, rows, total);
    }
    /// Fit timeline: the whole animation in the sheet's width.
    pub(super) fn fit(&mut self) {
        let width = (self.model.geometry.width - self.model.geometry.label_width - 24.).max(1.);
        let total = f64::from(self.model.total.max(1));
        self.model.geometry.tick_width = (width / total).clamp(ZOOM.0, ZOOM.1);
        let (rows, ticks) = (self.model.row_count, self.model.total);
        let y = self.model.geometry.scroll_y;
        self.model.geometry.scroll(0., y, rows, ticks);
    }
    /// The session is free for an edit: nothing of the timeline's is on its way to it, and it has heard of the frame on show.
    fn free(&self, documents: &Documents) -> bool {
        self.flight.is_none() && self.calls.is_empty() && self.sync.is_none() && documents.active().is_some_and(|d| d.view().is_ok())
    }
    /// Runs the queued edits once the session is free.
    pub(super) fn drain(&mut self, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        if self.recording.is_some() && self.free(documents) {
            self.add_recording(documents, session)?;
        }
        while !self.queued.is_empty() && self.free(documents) {
            let Some(edit) = self.queued.pop_front() else { break };
            // A document that turned busy under the edit (a save starting) takes it when it is free again.
            match self.apply(edit.clone(), documents, view, session, stage) {
                Err(message) if busy(&message) => {
                    self.queued.push_front(edit);
                    break;
                }
                other => other?,
            }
        }
        Ok(())
    }
    /// What the person did, now or when the session is free.
    pub(super) fn edit(&mut self, edit: Edit, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        match edit {
            // What only changes what the timeline shows happens at once.
            Edit::Filter(words) => {
                if words != self.model.filter {
                    self.model.filter = words;
                    self.display.stale = true;
                    let x = self.model.geometry.scroll_x;
                    self.model.geometry.scroll(x, 0., self.model.row_count, self.model.total);
                }
                Ok(())
            }
            Edit::Collapse { id } => {
                if !self.display.collapsed.remove(&id) {
                    self.display.collapsed.insert(id);
                }
                self.display.stale = true;
                Ok(())
            }
            Edit::Rename(id) => {
                self.model.renaming = id;
                Ok(())
            }
            Edit::Audio(super::super::audio::Edit::Open(open)) => {
                self.model.audio.open = open;
                Ok(())
            }
            Edit::Audio(super::super::audio::Edit::Select { clip, track }) => {
                self.model.audio.track = track.or_else(|| clip.as_deref().and_then(|id| self.model.audio.clip(id)).map(|(track, _)| track.id.clone()));
                self.model.audio.clip = clip;
                Ok(())
            }
            Edit::Audio(super::super::audio::Edit::ScrubSound(on)) => {
                self.model.audio.scrub_sound = on;
                Ok(())
            }
            Edit::Audio(super::super::audio::Edit::Import { path: Some(path), track, start }) => self.import(path, documents.files(), track, start),
            Edit::Onion { before, after } => {
                self.model.onion.before = before.min(99);
                self.model.onion.after = after.min(99);
                Ok(())
            }
            Edit::OnionSettings(onion) => {
                self.model.onion = Onion { before: onion.before.min(99), after: onion.after.min(99), opacity: onion.opacity.min(100), step: onion.step.clamp(1, 20), ..onion };
                Ok(())
            }
            Edit::DuplicateCard { index } | Edit::DeleteCard { index } | Edit::Hold { index, .. } if self.projection.as_ref().is_none_or(|p| index >= p.cards.len()) => Err(invalid()),
            // A card's copy is made from the frame on show: it goes to that card first.
            Edit::DuplicateCard { index } => {
                let tick = self.projection.as_ref().map_or(0, |p| p.cards[index].tick);
                if self.model.tick.floor() as u32 != tick {
                    self.seek(f64::from(tick), documents, session, stage)?;
                }
                self.later(Edit::DuplicateCard { index }, documents, view, session, stage)
            }
            edit => {
                // An edit ends playback and a scrub first, as every command that changes the document does.
                self.settle(documents, session, stage)?;
                self.later(edit, documents, view, session, stage)
            }
        }
    }
    fn later(&mut self, edit: Edit, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        if self.free(documents) && self.queued.is_empty() {
            match self.apply(edit.clone(), documents, view, session, stage) {
                Err(message) if busy(&message) => {}
                other => return other,
            }
        }
        // The frame on show reaches the document first; the edit runs right after it.
        self.push_sync();
        if self.queued.len() == QUEUE {
            self.queued.pop_front();
        }
        self.queued.push_back(edit);
        Ok(())
    }
    /// The selected layers that hold frames (the active layer when none is selected).
    fn ids(&self, view: &ViewState) -> Vec<String> {
        let mut ids: Vec<String> = view.layers().iter().filter(|id| self.projection.as_ref().is_some_and(|p| p.row_index.get(*id).is_some_and(|&at| !p.rows[at].folder))).cloned().collect();
        if ids.is_empty() && !self.model.active_layer.is_empty() {
            ids.push(self.model.active_layer.clone());
        }
        ids
    }
    /// Every row of the scene (`sheet-filmstrip.mjs` `ids`): what Simple mode's frames are made of.
    pub(super) fn all_ids(documents: &Documents) -> Vec<String> {
        let mut ids = vec!["scene".to_string(), "camera".to_string()];
        if let Some(order) = documents.active().and_then(|d| d.records().ok()).and_then(|r| r.path(&["_styk", "layers", "order"])).and_then(Value::elements) {
            ids.extend(order.iter().filter_map(|id| id.as_str().map(str::to_string)));
        }
        ids
    }
    /// The selected frames: the first and the last.
    fn span(&self, view: &ViewState) -> (usize, usize) {
        let tick = self.model.tick.max(0.).floor() as usize;
        (view.range().first().unwrap_or(tick), view.range().last().unwrap_or(tick))
    }
    fn session_call(&mut self, documents: &mut Documents, session: &mut answers::Session, method: &str, args: &[Value]) -> Result<Value, Msg> {
        let document = documents.active().map(|d| d.id()).ok_or_else(invalid)?;
        answers::call(documents, document, method, args, session)
    }
    /// The playhead follows the document after an edit that moved it (a duplicated frame, moved keys).
    pub(super) fn follow(&mut self, documents: &Documents, stage: Option<&Surface>) {
        if let Some(tick) = documents.active().and_then(|d| d.view().ok()).map(|v| v.tick)
            && self.shown.is_none_or(|shown| shown != tick)
        {
            self.shown = None;
            self.model.tick = tick;
            if let Some(stage) = stage {
                let _ = stage.event(crate::stage::Event::Frame(tick));
            }
        }
    }
    fn apply(&mut self, edit: Edit, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        let order: Vec<String> = documents
            .active()
            .and_then(|d| d.records().ok())
            .and_then(|r| r.path(&["_styk", "layers", "order"]))
            .and_then(Value::elements)
            .map(|order| order.iter().filter_map(|id| id.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let folder = |id: &str| self.projection.as_ref().and_then(|p| p.row_index.get(id).map(|&at| p.rows[at].folder)).unwrap_or(false);
        match edit {
            Edit::NewLayer { drawing } => {
                let options = if drawing { object(&[("drawing", Value::Bool(true))]) } else { object(&[]) };
                let made = self.session_call(documents, session, "createLayer", &[Value::Null, options])?;
                if let Some(id) = made.get("id").and_then(Value::as_str) {
                    view.set_layers(vec![id.to_string()]);
                    self.call("selectSheetLayer", &[Value::str(id), object(&[("contents", Value::Bool(self.model.mode == TimelineMode::Advanced))])]);
                    self.model.renaming = Some(id.to_string());
                    let x = self.model.geometry.scroll_x;
                    self.model.geometry.scroll(x, 0., self.model.row_count, self.model.total);
                }
                Ok(())
            }
            Edit::NewFolder => self.session_call(documents, session, "createLayerFolder", &[]).map(drop),
            Edit::DeleteLayer { id } => {
                if folder(&id) {
                    self.session_call(documents, session, "deleteLayerFolder", &[Value::str(&id)]).map(drop)
                } else {
                    self.session_call(documents, session, "deleteLayer", &[Value::str(&id), Value::Null]).map(drop)?;
                    let kept: Vec<String> = view.layers().iter().filter(|layer| **layer != id).cloned().collect();
                    view.set_layers(kept);
                    Ok(())
                }
            }
            Edit::RenameLayer { id, name } => {
                self.model.renaming = None;
                let method = if folder(&id) { "renameLayerFolder" } else { "renameLayer" };
                self.session_call(documents, session, method, &[Value::str(&id), Value::str(name.trim())]).map(drop)
            }
            Edit::Visible { id, visible } => self.session_call(documents, session, "setLayerVisible", &[Value::str(&id), Value::Bool(visible)]).map(drop),
            Edit::Locked { id, locked } => self.session_call(documents, session, "setLayerLocked", &[Value::str(&id), Value::Bool(locked)]).map(drop),
            Edit::Color { id, color } => {
                let color = color.and_then(|at| super::super::LAYER_COLORS.get(at)).map_or(Value::Null, |(name, _)| Value::str(name));
                self.session_call(documents, session, "setLayerColor", &[strings(&[id]), color]).map(drop)
            }
            Edit::Step { id, by } => {
                let index = order.iter().position(|layer| *layer == id).ok_or_else(invalid)?;
                // The list shows the frontmost layer first: up the list is later in the order.
                let to = (index as i64 - by).clamp(0, order.len() as i64 - 1);
                if to as usize == index {
                    return Ok(());
                }
                self.session_call(documents, session, "moveLayerTo", &[Value::str(&id), Value::Num(to as f64)]).map(drop)
            }
            Edit::Reorder { id, to } => {
                let p = self.projection.as_ref().ok_or_else(invalid)?;
                let target = self.display.rows.get(to).map(|&at| p.rows[at].id.clone()).ok_or_else(invalid)?;
                let (Some(index), Some(target)) = (order.iter().position(|layer| *layer == id), order.iter().position(|layer| *layer == target)) else {
                    return Err(Msg::new("errors.editorLayers.chooseAValidUserLayerPosition"));
                };
                if index == target {
                    return Ok(());
                }
                self.session_call(documents, session, "moveLayerTo", &[Value::str(&id), Value::Num(target as f64)]).map(drop)
            }
            Edit::MoveKeys { by, copy } => {
                let (first, last) = self.span(view);
                if by == 0 {
                    return Ok(());
                }
                let ids = self.ids(view);
                let replace = true;
                self.session_call(
                    documents,
                    session,
                    "sheetMoveFrames",
                    &[strings(&ids), Value::Num(first as f64), Value::Num(last as f64), Value::Num(by as f64), object(&[("copy", Value::Bool(copy)), ("replace", Value::Bool(replace))])],
                )?;
                let (first, last) = ((first as i64 + by).max(0) as usize, (last as i64 + by).max(0) as usize);
                view.set_timeline_selection(Selection::Span { first, last });
                self.anchor = self.anchor.map(|(row, _)| (row, first));
                self.seek(first as f64, documents, session, stage)
            }
            Edit::DuplicateCard { .. } => {
                let ids = Self::all_ids(documents);
                self.session_call(documents, session, "sheetDuplicateFrameAfter", &[strings(&ids)])?;
                self.follow(documents, stage);
                Ok(())
            }
            Edit::DeleteCard { index } => {
                let card = self.projection.as_ref().and_then(|p| p.cards.get(index).cloned()).ok_or_else(invalid)?;
                let ids = Self::all_ids(documents);
                self.session_call(documents, session, "sheetRemoveFrames", &[strings(&ids), Value::Num(f64::from(card.tick)), Value::Num(f64::from(card.end.max(card.tick + 1) - 1))]).map(drop)
            }
            Edit::Hold { index, frames } => {
                let card = self.projection.as_ref().and_then(|p| p.cards.get(index).cloned()).ok_or_else(invalid)?;
                let ids = Self::all_ids(documents);
                let frames = frames.clamp(1, 65535);
                let delta = i64::from(frames) - i64::from(card.end - card.tick);
                if delta > 0 {
                    self.session_call(documents, session, "sheetInsertFrames", &[strings(&ids), Value::Num(f64::from(card.end)), Value::Num(delta as f64)]).map(drop)
                } else if delta < 0 {
                    self.session_call(documents, session, "sheetRemoveFrames", &[strings(&ids), Value::Num(f64::from(card.tick + frames)), Value::Num(f64::from(card.end) - 1.)]).map(drop)
                } else {
                    Ok(())
                }
            }
            Edit::ShowAllLayers | Edit::UnlockAllLayers => {
                let (method, value) = if edit == Edit::ShowAllLayers { ("setLayerVisible", Value::Bool(true)) } else { ("setLayerLocked", Value::Bool(false)) };
                for id in order {
                    self.session_call(documents, session, method, &[Value::str(&id), value.clone()])?;
                }
                Ok(())
            }
            Edit::Frame(id) => self.frame(id, documents, view, session, stage),
            Edit::Copy | Edit::Cut | Edit::Paste => self.clipboard(edit, documents, view, session, stage),
            Edit::Easing(easing) => self.easing(easing, documents, view, session),
            Edit::Resize { id, tick, frames } => self
                .session_call(documents, session, "sheetSetDuration", &[Value::Num(f64::from(frames.clamp(1, 65535))), Value::str(&id), Value::Num(f64::from(tick))])
                .map(drop),
            Edit::DuplicateLayer { id } => self.duplicate_layer(&id, documents, view, session),
            Edit::Audio(edit) => self.audio_edit(edit, documents, session),
            Edit::Filter(_) | Edit::Collapse { .. } | Edit::Rename(_) | Edit::Onion { .. } | Edit::OnionSettings(_) => Ok(()),
        }
    }
    /// The registry's frame commands (`layer-timeline.mjs` `addFrame`, `extendKeyframe`, `removeFrames`,
    /// `clearKeys`; `timeline-hotkeys.mjs` for the blank and copied keys; `app.mjs` `add-frame` in Simple mode).
    fn frame(&mut self, id: CommandId, documents: &mut Documents, view: &mut ViewState, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        use CommandId::*;
        let simple = self.model.mode == TimelineMode::Simple;
        let (first, last) = self.span(view);
        let tick = self.model.tick.max(0.).floor();
        if simple {
            let ids = Self::all_ids(documents);
            let at = self.projection.as_ref().map_or(0, |p| p.cards.partition_point(|card| f64::from(card.tick) <= tick).saturating_sub(1));
            return match id {
                AddFrame => {
                    self.session_call(documents, session, "sheetDuplicateFrameAfter", &[strings(&ids)])?;
                    self.follow(documents, stage);
                    Ok(())
                }
                DeleteFrame | RemoveFrames => self.apply(Edit::DeleteCard { index: at }, documents, view, session, stage),
                ExtendKeyframe => {
                    let end = self.projection.as_ref().and_then(|p| p.cards.get(at)).map_or(tick as u32 + 1, |card| card.end);
                    self.session_call(documents, session, "sheetInsertFrames", &[strings(&ids), Value::Num(f64::from(end)), Value::Num(1.)]).map(drop)
                }
                InsertBlankKey | InsertCopiedKey => {
                    let ids = self.ids(view);
                    self.session_call(documents, session, "sheetInsertKey", &[strings(&ids), Value::Num(tick), object(&[("blank", Value::Bool(id == InsertBlankKey))])]).map(drop)
                }
                _ => Ok(()),
            };
        }
        let ids = self.ids(view);
        if ids.is_empty() {
            return Err(Msg::new("errors.layerTimeline.chooseALayer"));
        }
        let keys_at = |p: &Projection, id: &String, tick: u32| p.row_index.get(id).is_some_and(|&at| p.rows[at].exposures.iter().any(|key| key.tick == tick));
        match id {
            AddFrame => {
                let on_key = self.projection.as_ref().is_some_and(|p| ids.iter().all(|id| keys_at(p, id, first as u32)));
                if on_key {
                    // Every selected layer already holds a key here: the pose is copied into the next frame.
                    self.session_call(documents, session, "sheetDuplicateFrameAfter", &[strings(&ids)])?;
                    self.follow(documents, stage);
                    let tick = self.model.tick.max(0.).floor() as usize;
                    view.set_timeline_selection(Selection::Span { first: tick, last: tick });
                    Ok(())
                } else {
                    self.session_call(documents, session, "sheetInsertKey", &[strings(&ids), Value::Num(first as f64)]).map(drop)
                }
            }
            ExtendKeyframe => {
                for layer in &ids {
                    let span = self.projection.as_ref().and_then(|p| p.row_index.get(layer).map(|&at| &p.rows[at])).and_then(|row| {
                        row.exposures.iter().rev().find(|e| e.tick as usize <= first).map(|e| (e.tick, e.end))
                    });
                    let Some((start, end)) = span else { continue };
                    self.session_call(documents, session, "sheetSetDuration", &[Value::Num(f64::from(end - start + 1)), Value::str(layer), Value::Num(first as f64)])?;
                }
                Ok(())
            }
            DeleteFrame | RemoveFrames => {
                self.session_call(documents, session, "sheetRemoveFrames", &[strings(&ids), Value::Num(first as f64), Value::Num(last as f64)]).map(drop)
            }
            ClearKeys => {
                if last == 0 {
                    return Ok(());
                }
                self.session_call(documents, session, "sheetClearKeys", &[strings(&ids), Value::Num(first.max(1) as f64), Value::Num(last as f64)]).map(drop)
            }
            InsertBlankKey | InsertCopiedKey => {
                self.session_call(documents, session, "sheetInsertKey", &[strings(&ids), Value::Num(tick), object(&[("blank", Value::Bool(id == InsertBlankKey))])]).map(drop)
            }
            _ => Ok(()),
        }
    }
}

/// The rows on show for `filter` with `collapsed` folders folded, and each one's neighbours for the layer arrows.
#[cfg(test)]
pub(in crate::timeline) fn display_for_tests(p: &Projection, filter: &str, collapsed: &[&str]) -> (Vec<String>, Vec<(usize, usize)>) {
    let mut display = Display { collapsed: collapsed.iter().map(|id| id.to_string()).collect(), ..Display::default() };
    display.rebuild(p, filter);
    (display.rows.iter().map(|&at| p.rows[at].id.clone()).collect(), display.neighbors)
}
