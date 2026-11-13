use super::*;

pub(super) struct WaitingSlider {
    document: DocumentId,
    lineage: u64,
    binding: Binding,
    value: Option<f64>,
    end: Option<bool>,
}
pub(super) struct WaitingReorder {
    document: DocumentId,
    lineage: u64,
    row: RowId,
    origin: (f64, f64),
    motion: Option<(f64, f64, Option<RowId>)>,
    end: Option<bool>,
}

impl Panel {
    pub(super) fn slider_event(
        &mut self,
        binding: Binding,
        event: SliderEvent,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        // A begin settling a typed edit retains the latest absolute value and terminal,
        // bounded independently of the number of input events while the worker is busy.
        if let Some(waiting) = &mut self.waiting_slider {
            if waiting.binding == binding {
                match event {
                    SliderEvent::Move { value } if waiting.end.is_none() => {
                        waiting.value = Some(value)
                    }
                    SliderEvent::End if waiting.end.is_none() => waiting.end = Some(true),
                    SliderEvent::Cancel => waiting.end = Some(false),
                    _ => {}
                }
                return Ok(());
            }
        }
        if event == SliderEvent::Begin {
            self.finish(documents, session, effects);
            if !self.settled() {
                if let Some(d) = documents.active() {
                    self.waiting_slider = Some(WaitingSlider {
                        document: d.id(),
                        lineage: d.lineage(),
                        binding,
                        value: None,
                        end: None,
                    });
                }
                return Ok(());
            }
            let row = self.current_row(&binding.row)?;
            let field = find_field(&self.model.rows, &binding).ok_or_else(recipes::missing)?;
            let Control::Number(n) = &field.control else {
                return Err(recipes::missing());
            };
            if field.disabled || !n.slider {
                return Err(recipes::missing());
            }
            let mut number = NumberEdit::new(
                n.value,
                Range {
                    min: n.min,
                    max: n.max,
                },
                n.step,
                n.precision as u32,
            );
            number.focus();
            self.start_gesture(row, Some(binding.clone()), Some(number), None, documents)?;
            self.slider_active = true;
        } else {
            if !self.slider_active {
                return Ok(());
            }
            let Some(g) = self
                .gesture
                .as_mut()
                .filter(|g| g.binding.as_ref() == Some(&binding))
            else {
                self.slider_active = false;
                return Ok(());
            };
            if g.settle.is_some() {
                return Ok(());
            }
            let number = g.number.as_mut().ok_or_else(recipes::missing)?;
            match event {
                SliderEvent::Move { value } => {
                    if number.slider_value(value) {
                        g.preview = Some(recipes::number(&g.row, &binding, number.value()));
                    }
                }
                SliderEvent::End => {
                    number.enter();
                    g.settle = Some(true);
                    self.slider_active = false;
                }
                SliderEvent::Cancel => {
                    number.escape();
                    g.settle = Some(false);
                    self.slider_active = false;
                }
                SliderEvent::Begin => {}
            }
        }
        self.flush_gesture(documents, session, effects);
        self.paint_draft();
        Ok(())
    }

    pub(super) fn reorder_event(
        &mut self,
        event: RowDragEvent,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        if let Some(waiting) = &mut self.waiting_reorder {
            match event {
                RowDragEvent::Move { x, y, over } if waiting.end.is_none() => {
                    waiting.motion = Some((x, y, over))
                }
                RowDragEvent::End if waiting.end.is_none() => waiting.end = Some(true),
                RowDragEvent::Cancel => waiting.end = Some(false),
                _ => {}
            }
            return Ok(());
        }
        match event {
            RowDragEvent::Begin { row, x, y } => {
                if !x.is_finite() || !y.is_finite() {
                    return Ok(());
                }
                self.finish(documents, session, effects);
                if !self.settled() {
                    if let Some(d) = documents.active() {
                        self.waiting_reorder = Some(WaitingReorder {
                            document: d.id(),
                            lineage: d.lineage(),
                            row,
                            origin: (x, y),
                            motion: None,
                            end: None,
                        });
                    }
                    return Ok(());
                }
                let source = self.current_row(&row)?;
                if source.locked || matches!(row, RowId::Clip(_)) {
                    return Err(recipes::missing());
                }
                self.reorder = Some(Reorder {
                    row: source,
                    key: self.key(documents).ok_or_else(recipes::missing)?,
                    source: row,
                    origin: (x, y),
                    active: false,
                    over: None,
                });
            }
            RowDragEvent::Move { x, y, over } => {
                let Some(mut drag) = self.reorder.take() else {
                    return Ok(());
                };
                if !self.reorder_current(&drag, documents) {
                    return Ok(());
                }
                if x.is_finite() && y.is_finite() {
                    drag.active |= (x.floor() - drag.origin.0.floor()).abs() >= ROW_DRAG_THRESHOLD
                        || (y.floor() - drag.origin.1.floor()).abs() >= ROW_DRAG_THRESHOLD;
                    drag.over = over.filter(|over| {
                        drag.active
                            && same_stack(&drag.source, over)
                            && self.current_row(over).is_ok_and(|r| !r.locked)
                    });
                }
                self.reorder = Some(drag);
            }
            RowDragEvent::End => {
                let Some(drag) = self.reorder.take() else {
                    return Ok(());
                };
                if !self.reorder_current(&drag, documents) || !drag.active {
                    return Ok(());
                }
                if let Some(over) = drag.over.filter(|id| id != &drag.source) {
                    let source = drag.row;
                    let destination = self.current_row(&over)?;
                    self.submit(
                        recipes::action(&source, CommandId::VfxReorder, Some(destination.index))?,
                        None,
                        None,
                        documents,
                        session,
                        effects,
                    )?;
                }
            }
            RowDragEvent::Cancel => {
                self.reorder = None;
            }
        }
        self.paint_draft();
        Ok(())
    }

    fn reorder_current(&self, drag: &Reorder, documents: &Documents) -> bool {
        self.key(documents).is_some_and(|k| {
            k.document == drag.key.document
                && k.lineage == drag.key.lineage
                && k.revision == drag.key.revision
                && k.tick == drag.key.tick
                && k.uids == drag.key.uids
        }) && !drag.row.locked
    }

    pub(super) fn finish_waiting_pointer(&mut self) {
        if let Some(waiting) = &mut self.waiting_slider {
            waiting.end.get_or_insert(true);
        }
        self.waiting_reorder = None;
    }
    pub(super) fn resume_pointer(
        &mut self,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        if let Some(waiting) = self.waiting_slider.take() {
            if documents
                .active()
                .is_some_and(|d| d.id() == waiting.document && d.lineage() == waiting.lineage)
            {
                let b = waiting.binding;
                self.slider_event(b.clone(), SliderEvent::Begin, documents, session, effects)?;
                if let Some(value) = waiting.value {
                    self.slider_event(
                        b.clone(),
                        SliderEvent::Move { value },
                        documents,
                        session,
                        effects,
                    )?;
                }
                if let Some(commit) = waiting.end {
                    self.slider_event(
                        b,
                        if commit {
                            SliderEvent::End
                        } else {
                            SliderEvent::Cancel
                        },
                        documents,
                        session,
                        effects,
                    )?;
                }
            }
        } else if let Some(waiting) = self.waiting_reorder.take() {
            if documents
                .active()
                .is_some_and(|d| d.id() == waiting.document && d.lineage() == waiting.lineage)
            {
                self.reorder_event(
                    RowDragEvent::Begin {
                        row: waiting.row,
                        x: waiting.origin.0,
                        y: waiting.origin.1,
                    },
                    documents,
                    session,
                    effects,
                )?;
                if let Some((x, y, over)) = waiting.motion {
                    self.reorder_event(
                        RowDragEvent::Move { x, y, over },
                        documents,
                        session,
                        effects,
                    )?;
                }
                if let Some(commit) = waiting.end {
                    self.reorder_event(
                        if commit {
                            RowDragEvent::End
                        } else {
                            RowDragEvent::Cancel
                        },
                        documents,
                        session,
                        effects,
                    )?;
                }
            }
        }
        Ok(())
    }
}
fn same_stack(a: &RowId, b: &RowId) -> bool {
    match (a, b) {
        (RowId::Legacy { target: a, .. }, RowId::Legacy { target: b, .. }) => a == b,
        (RowId::Member { clip: a, .. }, RowId::Member { clip: b, .. }) => a == b,
        _ => false,
    }
}
