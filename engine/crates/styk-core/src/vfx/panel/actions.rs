use super::*;
impl Panel {
    pub(crate) fn update(
        &mut self,
        event: Event,
        documents: &mut Documents,
        session: &mut Session,
        host: &mut Host,
        focus: &mut FocusState,
        now: u64,
    ) -> Vec<Effect> {
        self.now = now;
        let mut effects = Vec::new();
        if let Err(error) = self.event(event, documents, session, host, focus, &mut effects) {
            self.waiting_slider = None;
            self.waiting_reorder = None;
            effects.push(notice(error));
        }
        self.paint_draft();
        self.sync_popup(host, focus, &mut effects);
        effects
    }
    fn event(
        &mut self,
        event: Event,
        documents: &mut Documents,
        session: &mut Session,
        host: &mut Host,
        focus: &mut FocusState,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        match event {
            Event::Slider { binding, event } => {
                self.slider_event(binding, event, documents, session, effects)?
            }
            Event::RowDrag(event) => self.reorder_event(event, documents, session, effects)?,
            Event::Wake { now } => {
                if let Some(previews) = &mut self.previews {
                    previews.poll();
                }
                self.now = now;
                if let Some(p) = &mut self.presets {
                    if let Some(result) = p.poll(now) {
                        if let Err(error) = result {
                            effects.push(notice(error.message()));
                        }
                        self.bump();
                    }
                }
                self.flush_gesture(documents, session, effects);
                self.flush_operation(documents, session, effects);
                if self.rename.as_ref().is_some_and(|r| r.settle) {
                    self.finish(documents, session, effects);
                }
                if self.gesture.is_none()
                    && self.operation.is_none()
                    && self.rename.is_none()
                    && self.cleanup.is_none()
                {
                    if let Err(error) = self.drain_call(session) {
                        if !busy(&error) {
                            effects.push(notice(error));
                        }
                    }
                }
                if self.edits_settled() && !self.model.pending {
                    self.resume_pointer(documents, session, effects)?;
                }
                if self.settled() && !self.model.pending {
                    if let Some((doc, lineage, event)) = self.deferred.take() {
                        if documents
                            .active()
                            .is_some_and(|d| d.id() == doc && d.lineage() == lineage)
                        {
                            self.event(event, documents, session, host, focus, effects)?;
                        }
                    }
                }
            }
            Event::Finish { now } => {
                self.now = now;
                if let Some(p) = &mut self.presets {
                    p.finish();
                    if let Some(Err(error)) = p.poll(now) {
                        effects.push(notice(error.message()));
                    }
                }
            }
            Event::Abandon => {
                self.waiting_slider = None;
                self.waiting_reorder = None;
                self.reorder = None;
                if let Some(p) = &mut self.presets {
                    p.abandon();
                }
                self.cancel_random();
                self.deferred = None;
            }
            Event::Field { binding, event } => {
                self.number_event(binding, event, documents, session, effects)?
            }
            Event::GizmoEnvironment(environment) => {
                self.state.environment = environment;
                self.bump();
            }
            Event::Gizmo(event) => self.gizmo_event(event, documents, session, effects)?,
            Event::Rename { row, event } => match event {
                TextEvent::Begin => {
                    self.finish(documents, session, effects);
                    let source = self.current_row(&row)?;
                    let clip = source.clip.ok_or_else(recipes::missing)?;
                    let key = self.key(documents).ok_or_else(recipes::missing)?;
                    self.rename = Some(Rename {
                        settle: false,
                        document: key.document,
                        lineage: key.lineage,
                        row,
                        text: if text(&clip, "name").is_empty() {
                            self.presentation.label(&contexts::name(&source.effect))
                        } else {
                            text(&clip, "name").to_owned()
                        },
                    });
                }
                TextEvent::Input(text) => {
                    if let Some(rename) = self.rename.as_mut().filter(|r| r.row == row) {
                        rename.text = text;
                    }
                }
                TextEvent::Enter | TextEvent::Blur => self.finish(documents, session, effects),
                TextEvent::Escape => {
                    self.rename = None;
                    self.bump();
                }
            },
            Event::PresetName(event) => {
                self.preset_name(event, documents, session, host, focus, effects)?
            }
            Event::ClosePopup => self.close_popup(host, focus, effects),
            event => {
                // Every non-draft intent settles the current editor before it changes selection, scope or timing.
                let aim = matches!(
                    event,
                    Event::Action {
                        id: CommandId::VfxAimPick,
                        ..
                    }
                )
                .then(|| self.model.aim.clone())
                .flatten();
                // Scrolling replaces controls, not the pointer gesture. Its bounded source
                // operand remains valid under the same document/lineage/revision/tick key.
                let reorder = matches!(event, Event::Viewport { .. })
                    .then(|| self.reorder.take())
                    .flatten();
                self.finish(documents, session, effects);
                self.reorder = reorder;
                if !self.settled() {
                    if let Some(d) = documents.active() {
                        self.deferred = Some((d.id(), d.lineage(), event));
                    }
                    return Ok(());
                }
                if aim.is_some() {
                    self.model.aim = aim;
                }
                match event {
                    Event::Visible(visible) => {
                        self.state.visible = visible;
                        if !visible {
                            self.close_popup(host, focus, effects);
                        }
                        self.bump();
                    }
                    Event::Scope(scope) => {
                        let ready = self.ready.as_ref().ok_or_else(recipes::missing)?;
                        let mut calls = Vec::new();
                        if matches!(scope, Scope::Figure | Scope::Connected) {
                            if let Some(row) = self
                                .state
                                .selected
                                .as_ref()
                                .and_then(|id| ready.rows.get(id))
                                .filter(|r| r.clip.is_some())
                            {
                                if let Target::Figure(uid) = row.target {
                                    if ready.key.uids.contains(&uid) {
                                        calls.push(Call::new(
                                            "setVfxClip",
                                            vec![
                                                Value::str(
                                                    contexts::clip_id(&row.id).unwrap_or(""),
                                                ),
                                                object([(
                                                    "includeAttached",
                                                    Value::Bool(scope == Scope::Connected),
                                                )]),
                                            ],
                                        ))
                                    }
                                }
                            } else {
                                for t in &ready.legacy_targets {
                                    if matches!(t, Target::Figure(_)) {
                                        calls.push(Call::new(
                                            "setVfxScope",
                                            vec![
                                                contexts::target_value(t),
                                                Value::Bool(scope == Scope::Connected),
                                            ],
                                        ));
                                    }
                                }
                            }
                        }
                        if !calls.is_empty() {
                            self.submit(
                                calls,
                                Some("Change effect target"),
                                None,
                                documents,
                                session,
                                effects,
                            )?;
                        }
                        self.state.scope = scope;
                        self.state.selected = None;
                        self.close_popup(host, focus, effects);
                        self.bump();
                    }
                    Event::Filter(filter) => {
                        self.state.filter = filter;
                        self.state.first = 0;
                        self.bump();
                    }
                    Event::Search(query) => {
                        self.state.query = query;
                        self.state.first = 0;
                        self.bump();
                    }
                    Event::Viewport { first, count } => {
                        self.state.first = first;
                        self.state.count = count.clamp(1, 128);
                        self.bump();
                    }
                    Event::Select(row) => {
                        let source = self.current_row(&row)?;
                        self.state.scope = match source.target {
                            Target::Scene => Scope::Scene,
                            Target::Segment { .. } => Scope::Selection,
                            _ => {
                                if source.scope {
                                    Scope::Connected
                                } else {
                                    Scope::Figure
                                }
                            }
                        };
                        self.state.selected = if self.state.selected.as_ref() == Some(&row) {
                            None
                        } else {
                            Some(row)
                        };
                        self.bump();
                    }
                    Event::Expand { row, open } => {
                        if open {
                            self.state.closed.remove(&row);
                            if let RowId::Member { clip, .. } = &row {
                                self.state.open.retain(
                                    |r| !matches!(r,RowId::Member{clip:owner,..} if owner==clip),
                                );
                                self.state.selected = Some(row.clone());
                            }
                            self.state.open.insert(row);
                        } else {
                            self.state.open.remove(&row);
                            self.state.closed.insert(row);
                        }
                        self.bump();
                    }
                    Event::Advanced { row, open } => {
                        if open {
                            self.state.advanced.insert(row);
                        } else {
                            self.state.advanced.remove(&row);
                        }
                        self.bump();
                    }
                    Event::Toggle { binding, value } => self.set_binding(
                        binding,
                        Value::Num(if value { 1. } else { 0. }),
                        documents,
                        session,
                        effects,
                    )?,
                    Event::Choose { binding, value } => {
                        self.set_binding(binding, Value::Num(value), documents, session, effects)?
                    }
                    Event::ChooseStep { binding, direction } => {
                        let field =
                            find_field(&self.model.rows, &binding).ok_or_else(recipes::missing)?;
                        if field.disabled {
                            return Ok(());
                        }
                        let Control::Choice { value, options } = &field.control else {
                            return Err(recipes::missing());
                        };
                        let Some(index) = options.iter().position(|o| o.value == *value) else {
                            return Err(recipes::missing());
                        };
                        let next = if direction > 0 {
                            options.iter().skip(index + 1).find(|o| !o.disabled)
                        } else if direction < 0 {
                            options[..index].iter().rev().find(|o| !o.disabled)
                        } else {
                            None
                        };
                        if let Some(next) = next {
                            self.set_binding(
                                binding,
                                Value::Num(next.value),
                                documents,
                                session,
                                effects,
                            )?;
                        }
                    }
                    Event::Paint { binding, json } => {
                        if json.len() > 64 * 1024 {
                            return Err(Msg::new("errors.paint.invalidPaintValue"));
                        }
                        let value = styk_doc::json::parse(json.as_bytes())
                            .map_err(|_| Msg::new("errors.paint.invalidPaintValue"))?;
                        self.set_binding(binding, value, documents, session, effects)?;
                    }
                    Event::Timing {
                        clip,
                        whole_animation,
                    } => {
                        let ready = self.ready.as_ref().ok_or_else(recipes::missing)?;
                        let start = ready.key.tick.floor();
                        let patch = if whole_animation {
                            object([
                                ("duration", Value::Null),
                                ("start", Value::Num(0.)),
                                ("offset", Value::Num(0.)),
                            ])
                        } else {
                            object([
                                ("start", Value::Num(start)),
                                (
                                    "duration",
                                    Value::Num((ready.total_ticks - start).min(24.).max(1.)),
                                ),
                                ("offset", Value::Num(0.)),
                            ])
                        };
                        self.submit(
                            vec![Call::new("setVfxClip", vec![Value::str(&clip), patch])],
                            None,
                            None,
                            documents,
                            session,
                            effects,
                        )?;
                    }
                    Event::Easing {
                        clip,
                        property,
                        easing,
                    } => {
                        let ready = self.ready.as_ref().ok_or_else(recipes::missing)?;
                        let row = ready
                            .rows
                            .get(&RowId::Clip(clip.clone()))
                            .ok_or_else(recipes::missing)?;
                        let c = row.clip.as_ref().ok_or_else(recipes::missing)?;
                        let keys = list(c.path(&["keys", &property]).unwrap_or(&Value::Null));
                        let time = contexts::local_time(c, ready.key.tick);
                        if let Some(key) = keys
                            .iter()
                            .rev()
                            .find(|k| num(k, "tick", 0.) <= time)
                            .or_else(|| keys.first())
                        {
                            self.submit(
                                vec![Call::new(
                                    "setVfxClipEasing",
                                    vec![
                                        Value::str(&clip),
                                        Value::str(&property),
                                        key.get("tick").cloned().unwrap_or(Value::Null),
                                        Value::str(contexts::easing_name(easing)),
                                    ],
                                )],
                                None,
                                None,
                                documents,
                                session,
                                effects,
                            )?;
                        }
                    }
                    Event::Channels { clip, selection } => {
                        let only = matches!(selection, ChannelSelection::Only(_));
                        self.choose_channels(clip, selection)?;
                        if only {
                            self.close_popup(host, focus, effects);
                        }
                    }
                    Event::ChannelSearch(query) => {
                        self.channel_query = query;
                        self.rebuild_popup()?;
                    }
                    Event::Aim { row, target } => {
                        self.aim(row, target, documents, session, effects)?
                    }
                    Event::Open {
                        kind,
                        anchor,
                        invoker,
                        keyboard,
                    } => self.open_popup(kind, anchor, invoker, keyboard, host, focus, effects)?,
                    Event::CatalogueMode(mode) => {
                        if !matches!(
                            self.popup_kind,
                            Some(PopupKind::Catalogue { combine: Some(_) })
                        ) {
                            self.catalogue_mode = mode;
                            self.catalogue_query.clear();
                            self.catalogue_category = None;
                        }
                        self.rebuild_popup()?;
                    }
                    Event::CatalogueSearch(query) => {
                        self.catalogue_query = query;
                        self.rebuild_popup()?;
                    }
                    Event::CatalogueCategory(category) => {
                        self.catalogue_category = category;
                        self.rebuild_popup()?;
                    }
                    Event::Action { id, payload } => {
                        self.action(id, payload, documents, session, host, focus, effects)?
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
    fn set_binding(
        &mut self,
        binding: Binding,
        value: Value,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        let row = self.current_row(&binding.row)?;
        let call = recipes::binding(&row, &binding, value)?;
        self.submit(vec![call], None, None, documents, session, effects)?;
        self.state.selected = Some(binding.row.clone());
        if let Some(id) = contexts::clip_id(&binding.row) {
            if let Some(property) = contexts::property(&row, &binding) {
                self.set_channels(id.into(), Some(vec![property.into()]));
            }
        }
        Ok(())
    }
    pub(super) fn set_channels(&mut self, clip: Id, properties: Option<Vec<Id>>) {
        self.channel_order.retain(|id| id != &clip);
        match properties {
            None => {
                self.state.channels.remove(&clip);
            }
            Some(mut properties) => {
                properties.sort();
                properties.dedup();
                self.state.channels.insert(clip.clone(), properties);
                self.channel_order.push_back(clip);
                if self.channel_order.len() > 256 {
                    if let Some(old) = self.channel_order.pop_front() {
                        self.state.channels.remove(&old);
                    }
                }
            }
        }
        self.bump();
    }
    fn choose_channels(&mut self, clip: Id, selection: ChannelSelection) -> Result<(), Msg> {
        let row = self.current_row(&RowId::Clip(clip.clone()))?;
        let c = row.clip.as_ref().ok_or_else(recipes::missing)?;
        let mut selected = contexts::channels(c, &self.state);
        match selection {
            ChannelSelection::Group {
                effect,
                selected: on,
            } => {
                for key in c
                    .get("keys")
                    .and_then(Value::as_obj)
                    .into_iter()
                    .flat_map(|o| o.iter())
                    .filter(|(k, v)| {
                        k.split(':').nth(2) == Some(&*effect) && v.array_len().unwrap_or(0) > 0
                    })
                    .map(|(k, _)| k.clone())
                {
                    if on {
                        selected.push(key)
                    } else {
                        selected.retain(|p| p != &key)
                    }
                }
                self.set_channels(clip, Some(selected));
            }
            ChannelSelection::All => self.set_channels(clip, None),
            ChannelSelection::Clear => self.set_channels(clip, Some(Vec::new())),
            ChannelSelection::Animated => {
                let keys = c
                    .get("keys")
                    .and_then(Value::as_obj)
                    .map(|keys| {
                        keys.iter()
                            .filter(|(_, v)| v.array_len().unwrap_or(0) > 0)
                            .map(|(k, _)| k.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                self.set_channels(clip, Some(keys));
            }
            ChannelSelection::Only(prop) => self.set_channels(clip, Some(vec![prop])),
            ChannelSelection::Toggle(prop) => {
                if selected.contains(&prop) {
                    selected.retain(|p| p != &prop)
                } else {
                    selected.push(prop)
                }
                self.set_channels(clip, Some(selected));
            }
        }
        Ok(())
    }
    fn action(
        &mut self,
        id: CommandId,
        payload: Payload,
        documents: &mut Documents,
        session: &mut Session,
        host: &mut Host,
        focus: &mut FocusState,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        use CommandId::*;
        if matches!(self.popup_kind, Some(PopupKind::RowMenu(_)))
            && !matches!(id, VfxMenu | VfxCombine | VfxSavePreset | VfxChannels)
        {
            self.close_popup(host, focus, effects);
        }
        if let (VfxScope, Payload::Scope(scope)) = (id, &payload) {
            return self.event(
                Event::Scope(*scope),
                documents,
                session,
                host,
                focus,
                effects,
            );
        }
        if let (VfxFilter, Payload::Filter(filter)) = (id, &payload) {
            return self.event(
                Event::Filter(*filter),
                documents,
                session,
                host,
                focus,
                effects,
            );
        }
        if id == VfxSeek {
            if let Payload::Seek(tick) = payload {
                if tick.is_finite() {
                    self.seek = Some(tick);
                }
            }
            return Ok(());
        }
        if id == VfxAdd {
            let Payload::Catalogue(id) = payload else {
                return Err(recipes::missing());
            };
            let preset = if let CatalogueId::User(id) = &id {
                self.presets.as_ref().and_then(|p| p.find(id))
            } else {
                None
            };
            let combine = match &self.popup_kind {
                Some(PopupKind::Catalogue { combine }) => combine.clone(),
                _ => None,
            };
            let calls = recipes::add(
                self.ready.as_ref().ok_or_else(recipes::missing)?,
                &id,
                combine.as_deref(),
                preset,
                self.model.scope,
            )?;
            self.submit(
                calls,
                Some("Add effects"),
                None,
                documents,
                session,
                effects,
            )?;
            self.close_popup(host, focus, effects);
            return Ok(());
        }
        if matches!(id, VfxPaste | VfxPasteValues) {
            return self.paste(
                id == VfxPasteValues,
                payload == Payload::LegacyClipboard,
                documents,
                session,
                effects,
            );
        }
        if let Payload::Name {
            id: Some(preset),
            text,
        } = &payload
        {
            if id == VfxMenu
                || matches!(id, VfxRenamePreset | VfxDeletePreset)
                    && matches!(self.popup_kind, Some(PopupKind::PresetMenu(_)))
            {
                let kind = match id {
                    VfxRenamePreset => PopupKind::RenamePreset(preset.clone()),
                    VfxDeletePreset => PopupKind::DeletePreset(preset.clone()),
                    _ => PopupKind::PresetMenu(preset.clone()),
                };
                let invoker = contexts::focus(
                    (id, format!("{payload:?}")),
                    crate::focus::InputRole::None,
                    None,
                )
                .id;
                return self.open_popup(
                    kind,
                    host.bound_of(invoker).unwrap_or_default(),
                    invoker,
                    false,
                    host,
                    focus,
                    effects,
                );
            }
            if matches!(id, VfxSavePreset | VfxRenamePreset) {
                self.preset_text = text.clone();
                return self.preset_name(
                    TextEvent::Enter,
                    documents,
                    session,
                    host,
                    focus,
                    effects,
                );
            }
            if id == VfxDeletePreset {
                self.presets
                    .as_mut()
                    .ok_or_else(|| presets::Error::Loading.message())?
                    .remove(preset)
                    .map_err(|e| e.message())?;
                self.close_popup(host, focus, effects);
                self.bump();
                return Ok(());
            }
        }
        let row_id = match &payload {
            Payload::Row(row)
            | Payload::Binding(Binding { row, .. })
            | Payload::Reorder { row, .. } => Some(row.clone()),
            Payload::Channel { clip, .. } => Some(RowId::Clip(clip.clone())),
            _ => self.state.selected.clone(),
        };
        if id == VfxCatalogue {
            let invoker = self
                .model
                .actions
                .iter()
                .find(|a| a.command == id)
                .ok_or_else(recipes::missing)?
                .focus
                .id;
            return self.open_popup(
                PopupKind::Catalogue { combine: None },
                host.bound_of(invoker).unwrap_or_default(),
                invoker,
                false,
                host,
                focus,
                effects,
            );
        }
        let row_id = row_id.ok_or_else(recipes::missing)?;
        let row = self.current_row(&row_id)?;
        match id {
            VfxSelect => {
                self.state.selected = Some(row_id);
                self.bump();
            }
            VfxMenu | VfxCombine | VfxSavePreset | VfxChannels => {
                let kind = match id {
                    VfxCombine => PopupKind::Catalogue {
                        combine: contexts::clip_id(&row_id).map(Id::from),
                    },
                    VfxSavePreset => PopupKind::SavePreset(
                        contexts::clip_id(&row_id)
                            .ok_or_else(recipes::missing)?
                            .into(),
                    ),
                    VfxChannels => PopupKind::Channels(
                        contexts::clip_id(&row_id)
                            .ok_or_else(recipes::missing)?
                            .into(),
                    ),
                    _ => PopupKind::RowMenu(row_id.clone()),
                };
                let invoker = self
                    .model
                    .popup
                    .as_ref()
                    .and_then(|p| match &p.body {
                        PopupBody::Menu { actions, .. } => {
                            actions.iter().find(|a| a.command == id).map(|a| a.focus.id)
                        }
                        _ => None,
                    })
                    .or_else(|| {
                        find_row(&self.model.rows, &row_id).and_then(|r| {
                            r.actions
                                .iter()
                                .find(|a| a.command == id)
                                .map(|a| a.focus.id)
                        })
                    })
                    .or_else(|| find_row(&self.model.rows, &row_id).map(|r| r.focus.id))
                    .ok_or_else(recipes::missing)?;
                self.open_popup(
                    kind,
                    host.bound_of(invoker).unwrap_or_default(),
                    invoker,
                    false,
                    host,
                    focus,
                    effects,
                )?;
            }
            VfxRename => {
                self.event(
                    Event::Rename {
                        row: row_id,
                        event: TextEvent::Begin,
                    },
                    documents,
                    session,
                    host,
                    focus,
                    effects,
                )?;
            }
            VfxAimPick => {
                if row.locked {
                    return Err(Msg::new(
                        "errors.editorVfx.unlockThisLayerBeforeEditingEffects",
                    ));
                }
                self.state.selected = Some(row_id.clone());
                self.model.aim = if self.model.aim.as_ref().is_some_and(|aim| aim.row == row_id) {
                    None
                } else {
                    let mut aim = find_row(&self.model.rows, &row_id)
                        .and_then(|r| r.aim.clone())
                        .ok_or_else(recipes::missing)?;
                    aim.label = crate::i18n::Label::key("vfxClipInspector.clickTheStage");
                    aim.picking = true;
                    Some(aim)
                };
                self.bump();
            }
            VfxAimClear => {
                let mut patch = object([("aimUid", Value::Num(0.)), ("aimHandle", Value::Num(0.))]);
                if let Some(p) = self
                    .ready
                    .as_ref()
                    .and_then(|r| r.aim_points.get(&row_id).copied())
                {
                    let fields = patch.make_obj().ok_or_else(recipes::missing)?;
                    fields.set("aimX", Value::Num(p.x));
                    fields.set("aimY", Value::Num(p.y));
                }
                self.submit(
                    vec![recipes::values(&row, patch)],
                    None,
                    None,
                    documents,
                    session,
                    effects,
                )?;
            }
            VfxShuffle => {
                let authored = row.effect.get("params").map_or(1., |p| num(p, "seed", 1.));
                let call = Call::new(
                    "setVfxClipParameters",
                    vec![
                        Value::str(contexts::clip_id(&row_id).ok_or_else(recipes::missing)?),
                        Value::str(row.effect_id()),
                    ],
                );
                self.submit(
                    vec![call],
                    None,
                    Some(RandomUse::Shuffle { authored }),
                    documents,
                    session,
                    effects,
                )?;
            }
            VfxCopy if row.clip.is_none() => {
                self.clipboard.legacy = Some((
                    Value::array(vec![row.effect.clone()]),
                    matches!(row.target, Target::Figure(_)).then_some(row.scope),
                ));
                self.bump();
            }
            VfxToggleKey => {
                let property = match payload {
                    Payload::Binding(binding) => {
                        contexts::property(&row, &binding).ok_or_else(recipes::missing)?
                    }
                    Payload::Channel { property, .. } => property.to_string(),
                    _ => self
                        .model
                        .keys
                        .as_ref()
                        .and_then(|k| k.selected.as_ref())
                        .map(|k| k.property.to_string())
                        .ok_or_else(recipes::missing)?,
                };
                let clip = row.clip.as_ref().ok_or_else(recipes::missing)?;
                let key = self.key(documents).ok_or_else(recipes::missing)?;
                let keys = list(clip.path(&["keys", &property]).unwrap_or(&Value::Null));
                let remains = keys.len() > 1
                    || !keys.iter().any(|k| {
                        num(k, "tick", 0.) == contexts::local_time(clip, key.tick).floor()
                    });
                let clip_id = text(clip, "id").to_owned();
                self.submit(
                    vec![Call::new(
                        "toggleVfxClipKey",
                        vec![
                            Value::str(&clip_id),
                            Value::str(&property),
                            Value::Num(key.tick),
                        ],
                    )],
                    None,
                    None,
                    documents,
                    session,
                    effects,
                )?;
                if remains {
                    self.set_channels(clip_id.into(), Some(vec![property.into()]));
                }
            }
            _ => {
                let index = match payload {
                    Payload::Reorder { index, .. } => Some(index),
                    _ => None,
                };
                let calls = recipes::action(&row, id, index)?;
                self.submit(calls, None, None, documents, session, effects)?;
                if id == VfxDelete {
                    // The receipt decides whether removal landed. A refusal keeps its row selected.
                    if let Some(operation) = &mut self.operation {
                        operation.selected = None;
                    }
                }
            }
        }
        Ok(())
    }
    fn paste(
        &mut self,
        values_only: bool,
        legacy: bool,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        let ready = self.ready.as_ref().ok_or_else(recipes::missing)?;
        let mut calls = Vec::new();
        if let Some(clipboard) = documents.clipboard("vfxClip").filter(|_| !legacy) {
            let effects = list(clipboard.path(&["clip", "effects"]).unwrap_or(&Value::Null));
            for target in &ready.targets {
                let mut call = Call::new(
                    "pasteVfxClip",
                    vec![
                        contexts::target_value(target),
                        object([("animation", Value::Bool(!values_only))]),
                    ],
                );
                call.kinds = draws::required(call.method, &effects);
                call.select = true;
                calls.push(call);
            }
        } else if let Some((stack, scope)) = &self.clipboard.legacy {
            let mut options = styk_doc::Obj::new();
            if let Some(include) = scope {
                options.set("includeAttached", Value::Bool(*include));
            }
            let mut call = Call::new(
                "pasteVfx",
                vec![
                    Value::array(ready.targets.iter().map(contexts::target_value).collect()),
                    stack.clone(),
                    Value::object(options),
                ],
            );
            for (_, current) in &ready.legacy_stacks {
                let mut next = list(current);
                for effect in list(stack) {
                    if let Some(at) = next.iter().position(|e| e.get("id") == effect.get("id")) {
                        if next[at].get("type") == effect.get("type") {
                            next[at] = effect;
                        } else {
                            call.kinds.push(Kind::Uuid);
                            next.push(effect);
                        }
                    } else {
                        next.push(effect);
                    }
                }
            }
            calls.push(call);
        } else {
            return Err(Msg::new("errors.editorVfxClips.copyAnEffectClipFirst"));
        }
        self.submit(
            calls,
            Some(if values_only {
                "Paste effect values"
            } else {
                "Paste effects"
            }),
            None,
            documents,
            session,
            effects,
        )
    }
    fn aim(
        &mut self,
        row: RowId,
        target: AimTarget,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        if target == AimTarget::Cancel {
            self.model.aim = None;
            return Ok(());
        }
        let source = self.current_row(&row)?;
        let patch = match target {
            AimTarget::Handle { uid, handle } => object([
                ("aimUid", Value::Num(f64::from(uid))),
                ("aimHandle", Value::Num(f64::from(handle))),
            ]),
            AimTarget::Stage(point) => self
                .ready
                .as_ref()
                .and_then(|r| r.control.as_ref())
                .ok_or_else(recipes::missing)?
                .aim(point),
            AimTarget::Cancel => return Ok(()),
        };
        self.model.aim = None;
        self.submit(
            vec![recipes::values(&source, patch)],
            None,
            None,
            documents,
            session,
            effects,
        )
    }
    fn gizmo_event(
        &mut self,
        event: gizmo::Event,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        match event {
            gizmo::Event::Begin { row, kind, point } => {
                self.finish(documents, session, effects);
                if !self.settled() {
                    return Err(Msg::new("app.preparing"));
                }
                let source = self.current_row(&row)?;
                let control = self
                    .ready
                    .as_ref()
                    .and_then(|r| r.control.as_ref())
                    .filter(|c| c.row == row)
                    .ok_or_else(recipes::missing)?;
                let drag = control.begin(kind, point).ok_or_else(recipes::missing)?;
                self.start_gesture(source, None, None, Some(drag), documents)?;
            }
            gizmo::Event::Move(point) => {
                if let Some(g) = &mut self.gesture {
                    if let Some(drag) = &g.gizmo {
                        g.preview = Some(recipes::values(&g.row, drag.patch(point)));
                    }
                }
            }
            gizmo::Event::End { lock } => {
                if let Some(g) = &mut self.gesture {
                    if let Some((uid, handle)) = lock {
                        if g.gizmo.as_ref().is_some_and(|d| d.kind == gizmo::Kind::Aim)
                            && g.row.clip.is_some()
                        {
                            g.terminal = Some(recipes::values(
                                &g.row,
                                object([
                                    ("aimUid", Value::Num(f64::from(uid))),
                                    ("aimHandle", Value::Num(f64::from(handle))),
                                ]),
                            ));
                        }
                    }
                    g.settle = Some(true);
                }
            }
            gizmo::Event::Cancel => {
                if let Some(g) = &mut self.gesture {
                    g.settle = Some(false);
                }
            }
        }
        self.flush_gesture(documents, session, effects);
        Ok(())
    }
}
