use super::*;
use crate::{
    focus::{FocusArea, FocusId, FocusTarget, InputRole, TargetKind},
    i18n::Label,
    overlay::{Kind as OverlayKind, Overlay, Reason},
};
impl Panel {
    /// Feature-specific focus traversal; ordinary Tab/Escape remain the shared focus/overlay owners'.
    pub(crate) fn popup_key(
        &self,
        key: &str,
        host: &Host,
        focus: &mut FocusState,
    ) -> Option<Effect> {
        let popup = self.model.popup.as_ref()?;
        if host.top().is_none_or(|top| top.id != popup.overlay) || focus.composing() {
            return None;
        }
        let target = match &popup.body {
            PopupBody::Catalogue { items, .. }
                if key == "ArrowDown" && focus.focused() == Some(self.catalogue_search_focus()) =>
            {
                items
                    .iter()
                    .flat_map(|item| &item.actions)
                    .find(|action| action.command == CommandId::VfxAdd && !action.disabled)
                    .map(|action| action.focus.id)
            }
            PopupBody::Channels { .. }
                if matches!(key, "ArrowDown" | "ArrowUp")
                    && focus.input_role() != InputRole::Text =>
            {
                let checkboxes: Vec<_> = self
                    .popup_targets(&popup.body)
                    .into_iter()
                    .filter(|target| target.enabled && target.input_role == InputRole::Checkbox)
                    .map(|target| target.id)
                    .collect();
                if checkboxes.is_empty() {
                    return None;
                }
                let current = checkboxes
                    .iter()
                    .position(|id| Some(*id) == focus.focused())
                    .map_or(-1, |i| i as isize);
                let next = (current + if key == "ArrowDown" { 1 } else { -1 })
                    .rem_euclid(checkboxes.len() as isize) as usize;
                Some(checkboxes[next])
            }
            _ => None,
        }?;
        focus.key_pressed();
        focus
            .focus(target)
            .map(|id| Effect::Overlay(crate::overlay::Effect::Focus(Some(id))))
    }
    fn popup_targets(&self, body: &PopupBody) -> Vec<FocusTarget> {
        let mut targets = Vec::new();
        let text_target = |id: FocusId| {
            let mut target = FocusTarget::new(id.0, FocusArea::Panels, TargetKind::TextEntry);
            target.input_role = InputRole::Text;
            target.history_owner = crate::focus::HistoryOwner::Vfx;
            target
        };
        match body {
            PopupBody::PresetName { .. } => targets.push(text_target(self.preset_name_focus())),
            PopupBody::Catalogue { combine, .. } => {
                if combine.is_none() {
                    for mode in [CatalogueMode::Effects, CatalogueMode::Presets] {
                        targets.push(FocusTarget::new(
                            self.catalogue_tab_focus(mode).0,
                            FocusArea::Panels,
                            TargetKind::Control,
                        ));
                    }
                }
                targets.push(text_target(self.catalogue_search_focus()));
            }
            PopupBody::Channels {
                clip,
                channels,
                groups,
                searchable,
                ..
            } => {
                for tool in ["all", "clear", "close"] {
                    targets.push(FocusTarget::new(
                        self.channel_tool_focus(clip, tool).0,
                        FocusArea::Panels,
                        TargetKind::Control,
                    ));
                }
                if *searchable {
                    targets.push(text_target(self.channel_search_focus()));
                }
                for group in groups.iter().filter(|g| g.visible) {
                    if group.show_heading {
                        let mut target = FocusTarget::new(
                            self.channel_group_focus(clip, &group.id).0,
                            FocusArea::Panels,
                            TargetKind::Control,
                        );
                        target.input_role = InputRole::Checkbox;
                        targets.push(target);
                    }
                    for channel in channels
                        .iter()
                        .filter(|c| c.visible && c.group_id == group.id)
                    {
                        let mut target = FocusTarget::new(
                            self.channel_focus(clip, &channel.property).0,
                            FocusArea::Panels,
                            TargetKind::Control,
                        );
                        target.input_role = InputRole::Checkbox;
                        target.enabled = channel.enabled;
                        targets.push(target);
                        let mut only = FocusTarget::new(
                            self.channel_only_focus(clip, &channel.property).0,
                            FocusArea::Panels,
                            TargetKind::Control,
                        );
                        only.enabled = channel.enabled;
                        targets.push(only);
                    }
                }
            }
            _ => {}
        }
        for action in body_actions(body) {
            let mut target =
                FocusTarget::new(action.focus.id.0, FocusArea::Panels, TargetKind::Control);
            target.enabled = !action.disabled;
            targets.push(target);
        }
        targets
    }
    pub(super) fn sync_popup(
        &mut self,
        host: &mut Host,
        focus: &mut FocusState,
        effects: &mut Vec<Effect>,
    ) {
        if self.model.popup.is_none() {
            return;
        }
        if self.rebuild_popup().is_err() {
            return;
        }
        if let Some(popup) = &self.model.popup {
            let targets = self.popup_targets(&popup.body);
            if let Some(id) = host
                .stack_mut()
                .register_targets(popup.overlay, targets, focus)
            {
                effects.push(Effect::Overlay(crate::overlay::Effect::Focus(Some(id))));
            }
        }
    }
    pub(super) fn close_popup(
        &mut self,
        host: &mut Host,
        focus: &mut FocusState,
        effects: &mut Vec<Effect>,
    ) {
        if let Some(popup) = self.model.popup.take() {
            host.event(
                crate::overlay::host::Event::Animate {
                    id: popup.overlay,
                    kind: None,
                },
                focus,
                self.now,
            );
            effects.extend(
                host.stack_mut()
                    .request_close(popup.overlay, Reason::Selected, focus)
                    .into_iter()
                    .map(Effect::Overlay),
            );
        }
        self.popup_kind = None;
        self.replace_preset = None;
    }
    pub(super) fn open_popup(
        &mut self,
        kind: PopupKind,
        anchor: crate::overlay::placement::Rect,
        invoker: FocusId,
        keyboard: bool,
        host: &mut Host,
        focus: &mut FocusState,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        if matches!(kind, PopupKind::Catalogue { .. })
            && (self.model.pending || self.ready.is_none())
        {
            return Err(Msg::new("app.preparing"));
        }
        self.close_popup(host, focus, effects);
        self.channel_query.clear();
        if let PopupKind::Catalogue { combine } = &kind {
            self.catalogue_query.clear();
            self.catalogue_category = None;
            if combine.is_some() {
                self.catalogue_mode = CatalogueMode::Effects;
            }
        }
        self.preset_text = match &kind {
            PopupKind::SavePreset(id) => self
                .current_row(&RowId::Clip(id.clone()))?
                .clip
                .as_ref()
                .map(|c| {
                    let title = text(c, "name");
                    if title.is_empty() {
                        c.get("effects")
                            .and_then(|e| e.item(0))
                            .map(|e| self.presentation.label(&contexts::name(&e)))
                            .unwrap_or_default()
                    } else {
                        title.to_owned()
                    }
                })
                .unwrap_or_default(),
            PopupKind::RenamePreset(id) => self
                .presets
                .as_ref()
                .and_then(|p| p.find(id))
                .map(|p| text(&p, "name").to_owned())
                .ok_or_else(recipes::missing)?,
            _ => String::new(),
        };
        let dialog = matches!(
            kind,
            PopupKind::SavePreset(_) | PopupKind::RenamePreset(_) | PopupKind::DeletePreset(_)
        );
        self.popup_kind = Some(kind);
        let body = self.popup_body()?;
        let id = host.fresh_id();
        let mut overlay = Overlay::new(
            id,
            if dialog {
                OverlayKind::Dialog
            } else {
                OverlayKind::Popover
            },
        );
        overlay.anchor = Some(invoker);
        overlay.outside_press = true;
        overlay.keyboard_scope = true;
        let targets = self.popup_targets(&body);
        // The reference focuses the catalogue search and the channel menu's first input on every open.
        let initial = match &body {
            PopupBody::Catalogue { .. } => Some(self.catalogue_search_focus()),
            PopupBody::Channels { .. } => targets
                .iter()
                .find(|t| {
                    t.enabled && matches!(t.input_role, InputRole::Text | InputRole::Checkbox)
                })
                .map(|t| t.id),
            _ => keyboard
                .then(|| targets.iter().find(|t| t.enabled).map(|t| t.id))
                .flatten(),
        };
        let opened = host
            .stack_mut()
            .open(overlay, focus, targets, initial)
            .map_err(|e| Msg::owned(e.to_owned()))?;
        effects.extend(opened.into_iter().map(Effect::Overlay));
        host.event(
            crate::overlay::host::Event::Animate {
                id,
                kind: Some(crate::overlay::host::Animation::Entry(if dialog {
                    OverlayKind::Dialog
                } else {
                    OverlayKind::Popover
                })),
            },
            focus,
            self.now,
        );
        self.model.popup = Some(Popup {
            anchor,
            overlay: id,
            invoker,
            body,
        });
        Ok(())
    }
    pub(super) fn rebuild_popup(&mut self) -> Result<(), Msg> {
        if self.model.popup.is_some() {
            let body = self.popup_body()?;
            if let Some(p) = &mut self.model.popup {
                p.body = body;
            }
        }
        Ok(())
    }
    fn popup_body(&self) -> Result<PopupBody, Msg> {
        let kind = self.popup_kind.as_ref().ok_or_else(recipes::missing)?;
        if let (Some(existing), PopupKind::SavePreset(clip)) = (&self.replace_preset, kind) {
            let preset = self
                .presets
                .as_ref()
                .and_then(|p| p.find(existing))
                .ok_or_else(recipes::missing)?;
            return Ok(PopupBody::Confirm {
                title: Msg::new("vfxPresetUi.replace").with("name", text(&preset, "name")),
                description: Msg::new("vfxPresetUi.thatPresetTakesThisEffectSSettingsFigures"),
                confirm: contexts::action(
                    CommandId::VfxSavePreset,
                    Payload::Name {
                        id: Some(clip.clone()),
                        text: self.preset_text.clone(),
                    },
                    "vfxPresetUi.replace2",
                    self.presets.as_ref().is_none_or(|p| !p.ready()),
                ),
            });
        }
        let mut body = match kind {
            PopupKind::Catalogue { combine } => {
                let items = self.catalogue(
                    combine.as_deref(),
                    self.catalogue_mode,
                    &self.catalogue_query,
                    self.catalogue_category.as_deref(),
                );
                let mut categories: Vec<OptionRow<Id>> = Vec::new();
                for item in &items {
                    if categories.iter().any(|c| c.label == item.category) {
                        continue;
                    }
                    let value = if matches!(item.id, CatalogueId::User(_)) {
                        Some(Id::from("My presets"))
                    } else {
                        styk_eval::vfx::ui::catalogue()
                            .get("categories")
                            .and_then(Value::as_obj)
                            .and_then(|entries| {
                                entries
                                    .iter()
                                    .find(|(_, key)| {
                                        key.as_str().is_some_and(|key| {
                                            item.category == Label::Msg(Msg::owned(key.to_owned()))
                                        })
                                    })
                                    .map(|(category, _)| category.clone())
                            })
                    };
                    if let Some(value) = value {
                        categories.push(OptionRow {
                            value,
                            label: item.category.clone(),
                            disabled: false,
                        });
                    }
                }
                PopupBody::Catalogue {
                    mode: self.catalogue_mode,
                    query: self.catalogue_query.clone(),
                    category: self.catalogue_category.clone(),
                    categories,
                    items,
                    combine: combine.clone(),
                }
            }
            PopupKind::RowMenu(row) => {
                let row = self.current_row(row)?;
                PopupBody::Menu {
                    title: contexts::name(&row.effect),
                    actions: contexts::row_menu(&row),
                }
            }
            PopupKind::PresetMenu(id) => {
                let preset = self
                    .presets
                    .as_ref()
                    .and_then(|p| p.find(id))
                    .ok_or_else(recipes::missing)?;
                PopupBody::Menu {
                    title: Label::plain(text(&preset, "name")),
                    actions: vec![
                        contexts::action(
                            CommandId::VfxRenamePreset,
                            Payload::Name {
                                id: Some(id.clone()),
                                text: text(&preset, "name").into(),
                            },
                            "vfxPresetUi.rename",
                            false,
                        ),
                        contexts::action(
                            CommandId::VfxDeletePreset,
                            Payload::Name {
                                id: Some(id.clone()),
                                text: String::new(),
                            },
                            "vfxPresetUi.delete",
                            false,
                        ),
                    ],
                }
            }
            PopupKind::Channels(id) => {
                let row = self.current_row(&RowId::Clip(id.clone()))?;
                let clip = row.clip.as_ref().ok_or_else(recipes::missing)?;
                let selected = contexts::channels(clip, &self.state);
                let mut channels = Vec::new();
                let mut groups = Vec::new();
                let query = self.channel_query.to_lowercase();
                for effect in list(&row.stack) {
                    let group = contexts::effect_name(clip, &effect);
                    let group_id = Id::from(text(&effect, "id"));
                    let first = channels.len();
                    for (property, keys) in clip
                        .get("keys")
                        .and_then(Value::as_obj)
                        .into_iter()
                        .flat_map(|o| o.iter())
                    {
                        if keys.array_len().unwrap_or(0) == 0
                            || property.split(':').nth(2) != Some(&*group_id)
                        {
                            continue;
                        }
                        let label = contexts::channel_label(property);
                        let visible = format!(
                            "{} {}",
                            self.presentation.label(&group),
                            self.presentation.label(&label)
                        )
                        .to_lowercase()
                        .contains(&query);
                        channels.push(Channel {
                            property: property.clone(),
                            label,
                            group: group.clone(),
                            group_id: group_id.clone(),
                            visible,
                            selected: selected.contains(property),
                            animated: true,
                            enabled: true,
                        });
                    }
                    let entries = &channels[first..];
                    if entries.is_empty() {
                        continue;
                    }
                    let count = entries.iter().filter(|c| c.selected).count();
                    groups.push(ChannelGroup {
                        id: group_id,
                        label: group,
                        icon: styk_eval::vfx::Kind::from_name(text(&effect, "type"))
                            .map(styk_eval::vfx::ui::effect)
                            .and_then(|ui| ui.get("icon"))
                            .and_then(Value::as_str)
                            .unwrap_or("effects"),
                        show_heading: false,
                        selected: count == entries.len(),
                        indeterminate: count > 0 && count < entries.len(),
                        visible: entries.iter().any(|c| c.visible),
                    });
                }
                if groups.len() > 1 {
                    for group in &mut groups {
                        group.show_heading = true;
                    }
                }
                PopupBody::Channels {
                    clip: id.clone(),
                    searchable: channels.len() > 8,
                    channels,
                    groups,
                    query: self.channel_query.clone(),
                    all: !self.state.channels.contains_key(id),
                    animated: false,
                }
            }
            PopupKind::SavePreset(id) | PopupKind::RenamePreset(id) => {
                let save = matches!(kind, PopupKind::SavePreset(_));
                let invalid = if presets::data::name(&self.preset_text).is_empty() {
                    Some(Msg::new("vfxPresetUi.nameThePreset"))
                } else if !save {
                    self.presets
                        .as_ref()
                        .and_then(|p| p.named(&self.preset_text))
                        .filter(|p| text(p, "id") != &**id)
                        .map(|p| presets::Error::DuplicateName(text(&p, "name").into()).message())
                } else {
                    None
                };
                let valid = invalid.is_none();
                PopupBody::PresetName {
                    title: Msg::new(if save {
                        "vfxClipInspector.saveAsPreset"
                    } else {
                        "vfxPresetUi.rename"
                    }),
                    draft: TextDraft {
                        text: self.preset_text.clone(),
                        invalid,
                        max_utf16: Some(60),
                    },
                    confirm: contexts::action(
                        if save {
                            CommandId::VfxSavePreset
                        } else {
                            CommandId::VfxRenamePreset
                        },
                        Payload::Name {
                            id: Some(id.clone()),
                            text: self.preset_text.clone(),
                        },
                        if save {
                            "vfxPresetUi.save"
                        } else {
                            "vfxPresetUi.rename"
                        },
                        !valid || self.presets.as_ref().is_none_or(|p| !p.ready()),
                    ),
                }
            }
            PopupKind::DeletePreset(id) => PopupBody::Confirm {
                title: Msg::new("vfxPresetUi.delete2").with(
                    "name",
                    self.presets
                        .as_ref()
                        .and_then(|p| p.find(id))
                        .map(|p| text(&p, "name").to_owned())
                        .unwrap_or_default(),
                ),
                description: Msg::new("vfxPresetUi.effectsAlreadyAddedFromItStayAsThey"),
                confirm: contexts::action(
                    CommandId::VfxDeletePreset,
                    Payload::Name {
                        id: Some(id.clone()),
                        text: String::new(),
                    },
                    "vfxPresetUi.delete",
                    false,
                ),
            },
            PopupKind::Paint(binding) => {
                let field = find_field(&self.model.rows, binding).ok_or_else(recipes::missing)?;
                let Control::Paint(paint) = &field.control else {
                    return Err(recipes::missing());
                };
                PopupBody::Paint {
                    binding: binding.clone(),
                    paint: paint.clone(),
                }
            }
        };
        if let PopupBody::PresetName { confirm, .. } | PopupBody::Confirm { confirm, .. } =
            &mut body
        {
            confirm.popup = None;
        }
        Ok(body)
    }
    pub(super) fn catalogue(
        &self,
        combine: Option<&str>,
        mode: CatalogueMode,
        query: &str,
        category: Option<&str>,
    ) -> Vec<CatalogueItem> {
        let targets = self
            .ready
            .as_ref()
            .map(|r| r.targets.as_slice())
            .unwrap_or(&[]);
        let scene = targets.first() == Some(&Target::Scene);
        let available = |kind: styk_eval::vfx::Kind| {
            if scene {
                kind.on_scene()
            } else {
                !kind.scene_only() && kind.name() != "vignette"
            }
        };
        let locked = self.model.locked || targets.is_empty();
        let query = query.to_lowercase();
        let mut entries = Vec::new();
        if mode == CatalogueMode::Effects {
            let mut kinds = styk_eval::vfx::Kind::ALL.to_vec();
            kinds.sort_by_key(|k| !k.is_generator());
            for kind in kinds {
                if !available(kind) {
                    continue;
                }
                let ui = styk_eval::vfx::ui::effect(kind);
                let label = contexts::message(ui, "nameKey", "vfxInspector.effects");
                if !query.is_empty()
                    && !format!(
                        "{} {}",
                        self.presentation.label(&label),
                        self.presentation.label(&contexts::message(
                            ui,
                            "categoryKey",
                            "vfxInspector.effects"
                        ))
                    )
                    .to_lowercase()
                    .contains(&query)
                {
                    continue;
                }
                if category.is_some_and(|c| c != kind.category()) {
                    continue;
                }
                let disabled = locked
                    || combine.is_some_and(|id| {
                        self.ready
                            .as_ref()
                            .and_then(|r| r.rows.get(&RowId::Clip(id.into())))
                            .is_none_or(|r| r.stack.array_len().unwrap_or(0) >= 16)
                    });
                let id = CatalogueId::Effect(kind.name().into());
                entries.push(CatalogueItem {
                    suggestion_meta: None,
                    id: id.clone(),
                    name: label,
                    description: contexts::message(ui, "descriptionKey", "vfxInspector.addEffect"),
                    category: contexts::message(ui, "categoryKey", "vfxInspector.effects"),
                    tile_category: contexts::message(ui, "categoryKey", "vfxInspector.effects"),
                    icon: ui.get("icon").and_then(Value::as_str).unwrap_or("effects"),
                    disabled,
                    reason: (!available(kind)).then(|| {
                        Msg::new("errors.editorVfx.thisEffectIsNotAvailableForTheSelected")
                    }),
                    preview: self.previews.as_ref().and_then(|p| p.get(kind)),
                    actions: vec![contexts::action(
                        CommandId::VfxAdd,
                        Payload::Catalogue(id),
                        "vfxInspector.add",
                        disabled,
                    )],
                    effect_count: 1,
                });
            }
        } else if combine.is_none() {
            if let Some(presets) = styk_edit::vfx::presets().as_obj() {
                for (id, definitions) in presets.iter() {
                    let ui = styk_eval::vfx::ui::catalogue()
                        .get("presets")
                        .and_then(|p| p.get(id))
                        .unwrap_or(&Value::Null);
                    let label = ui
                        .get("nameKey")
                        .and_then(Value::as_str)
                        .map(|s| Label::Msg(Msg::owned(s.to_owned())))
                        .unwrap_or_else(|| Label::plain(id.clone()));
                    if !query.is_empty()
                        && !format!(
                            "{} {}",
                            self.presentation.label(&label),
                            self.presentation
                                .label(&Label::key("vfxCatalog.category.looks"))
                        )
                        .to_lowercase()
                        .contains(&query)
                    {
                        continue;
                    }
                    if category.is_some_and(|c| c != "Looks") {
                        continue;
                    }
                    let allowed = list(definitions).iter().all(|d| {
                        d.item(0)
                            .and_then(|v| v.as_str().and_then(styk_eval::vfx::Kind::from_name))
                            .is_some_and(available)
                    });
                    if !allowed {
                        continue;
                    }
                    let disabled = locked;
                    let identity = CatalogueId::Builtin(id.clone());
                    entries.push(CatalogueItem {
                        suggestion_meta: None,
                        id: identity.clone(),
                        name: label,
                        description: Label::Msg(Msg::count(
                            "counts.effects",
                            definitions.array_len().unwrap_or(0) as f64,
                        )),
                        category: Label::key("vfxCatalog.category.looks"),
                        tile_category: Label::key("vfxCatalog.category.looks"),
                        icon: ui.get("icon").and_then(Value::as_str).unwrap_or("effects"),
                        disabled,
                        reason: None,
                        preview: None,
                        actions: vec![contexts::action(
                            CommandId::VfxAdd,
                            Payload::Catalogue(identity),
                            "vfxInspector.add",
                            disabled,
                        )],
                        effect_count: definitions.array_len().unwrap_or(0),
                    });
                }
            }

            if let Some(presets) = &self.presets {
                for preset in presets.values() {
                    let title = text(&preset, "name");
                    if category.is_some_and(|c| c != "My presets") {
                        continue;
                    }
                    let effects = list(preset.get("effects").unwrap_or(&Value::Null));
                    let allowed = effects.iter().all(|e| {
                        styk_eval::vfx::Kind::from_name(text(e, "type")).is_some_and(available)
                    });
                    if !allowed {
                        continue;
                    }
                    let single = if effects.len() == 1 {
                        effects.first()
                    } else {
                        None
                    };
                    let summary = single.map_or_else(
                        || Label::Msg(Msg::count("counts.effects", effects.len() as f64)),
                        contexts::name,
                    );
                    let description = if preset
                        .get("keys")
                        .and_then(Value::as_obj)
                        .is_some_and(|k| !k.is_empty())
                    {
                        Label::Msg(
                            Msg::new("vfxPresetUi.animatedSummary")
                                .with("summary", summary)
                                .with("count", effects.len()),
                        )
                    } else {
                        summary
                    };
                    if !query.is_empty()
                        && !format!("{title} {}", self.presentation.label(&description))
                            .to_lowercase()
                            .contains(&query)
                    {
                        continue;
                    }
                    let ui = single
                        .and_then(|e| styk_eval::vfx::Kind::from_name(text(e, "type")))
                        .map(styk_eval::vfx::ui::effect);
                    let id = Id::from(text(&preset, "id"));
                    let identity = CatalogueId::User(id.clone());
                    let disabled = locked || !presets.ready();
                    entries.push(CatalogueItem {
                        suggestion_meta: None,
                        id: identity.clone(),
                        name: Label::plain(title),
                        description,
                        category: Label::key("vfxPresetUi.myPresets"),
                        tile_category: ui
                            .map(|u| {
                                contexts::message(u, "categoryKey", "vfxCatalog.category.looks")
                            })
                            .unwrap_or_else(|| Label::key("vfxCatalog.category.looks")),
                        icon: ui
                            .and_then(|u| u.get("icon"))
                            .and_then(Value::as_str)
                            .unwrap_or("effects"),
                        disabled,
                        reason: None,
                        preview: None,
                        actions: vec![
                            contexts::action(
                                CommandId::VfxAdd,
                                Payload::Catalogue(identity),
                                "vfxInspector.add",
                                disabled,
                            ),
                            contexts::action(
                                CommandId::VfxMenu,
                                Payload::Name {
                                    id: Some(id),
                                    text: String::new(),
                                },
                                "vfxInspector.actions",
                                false,
                            ),
                        ],
                        effect_count: effects.len(),
                    });
                }
            }
        }
        // Match stable category groups; My presets precede built-ins.
        let mut categories = Vec::new();
        for item in &entries {
            if !categories.contains(&item.category) {
                categories.push(item.category.clone());
            }
        }
        categories.sort_by_key(|label| {
            if *label == Label::key("vfxCatalog.category.generate") {
                0
            } else if *label == Label::key("vfxCatalog.category.looks") {
                1
            } else {
                2
            }
        });
        entries.sort_by_key(|item| {
            if matches!(item.id, CatalogueId::User(_)) {
                0
            } else {
                1 + categories
                    .iter()
                    .position(|c| c == &item.category)
                    .unwrap_or(0)
            }
        });
        entries
    }
    pub(super) fn preset_name(
        &mut self,
        event: TextEvent,
        documents: &mut Documents,
        session: &mut Session,
        host: &mut Host,
        focus: &mut FocusState,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        match event {
            TextEvent::Begin => {}
            TextEvent::Input(text) => {
                self.preset_text = text;
                self.rebuild_popup()?;
            }
            TextEvent::Escape => self.close_popup(host, focus, effects),
            TextEvent::Blur => {}
            TextEvent::Enter => {
                let kind = self.popup_kind.clone().ok_or_else(recipes::missing)?;
                let name = self.preset_text.clone();
                match kind {
                    PopupKind::SavePreset(id) => {
                        let clip = self
                            .current_row(&RowId::Clip(id))?
                            .clip
                            .ok_or_else(recipes::missing)?;
                        let presets = self
                            .presets
                            .as_ref()
                            .filter(|p| p.ready())
                            .ok_or_else(|| presets::Error::Loading.message())?;
                        let created = self
                            .wall
                            .as_ref()
                            .ok_or_else(|| Msg::new("native.vfx.presetsFailed"))?
                            .unix_millis();
                        if let Some(existing) = presets.named(&name) {
                            let id = Id::from(text(&existing, "id"));
                            if self.replace_preset.as_ref() != Some(&id) {
                                self.replace_preset = Some(id);
                                self.rebuild_popup()?;
                                return Ok(());
                            }
                            self.presets
                                .as_mut()
                                .ok_or_else(|| presets::Error::Loading.message())?
                                .save(&clip, &name, &id, created)
                                .map_err(|e| e.message())?;
                        } else {
                            self.submit(
                                Vec::new(),
                                None,
                                Some(RandomUse::Preset {
                                    clip,
                                    name,
                                    created,
                                }),
                                documents,
                                session,
                                effects,
                            )?;
                        }
                    }
                    PopupKind::RenamePreset(id) => {
                        self.presets
                            .as_mut()
                            .ok_or_else(|| presets::Error::Loading.message())?
                            .rename(&id, &name)
                            .map_err(|e| e.message())?;
                    }
                    _ => return Err(recipes::missing()),
                }
                self.close_popup(host, focus, effects);
                self.bump();
            }
        }
        Ok(())
    }
}
fn body_actions(body: &PopupBody) -> Vec<&Action> {
    match body {
        PopupBody::Menu { actions, .. } => actions.iter().collect(),
        PopupBody::Catalogue { items, .. } => items.iter().flat_map(|i| i.actions.iter()).collect(),
        PopupBody::PresetName { confirm, .. } | PopupBody::Confirm { confirm, .. } => vec![confirm],
        _ => Vec::new(),
    }
}
