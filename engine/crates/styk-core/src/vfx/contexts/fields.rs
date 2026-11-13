use super::*;
pub(crate) fn property(row: &Row, binding: &Binding) -> Option<String> {
    match &binding.property {
        Property::Parameter(param) => Some(format!(
            "vfx1:{}:{}:{param}",
            text(&row.effect, "type"),
            row.effect_id()
        )),
        _ => None,
    }
}
pub(crate) fn channels(clip: &Value, state: &State) -> Vec<Id> {
    state
        .channels
        .get(text(clip, "id"))
        .cloned()
        .unwrap_or_else(|| {
            clip.get("keys")
                .and_then(Value::as_obj)
                .map(|o| o.keys().cloned().collect())
                .unwrap_or_default()
        })
        .into_iter()
        .filter(|p| valid_property(clip, p))
        .collect()
}
pub(crate) fn valid_property(clip: &Value, property: &str) -> bool {
    if clip
        .path(&["keys", property])
        .and_then(Value::array_len)
        .unwrap_or(0)
        > 0
    {
        return true;
    }
    let parts: Vec<_> = property.split(':').collect();
    parts.len() == 4
        && parts[0] == "vfx1"
        && list(clip.get("effects").unwrap_or(&Value::Null))
            .iter()
            .any(|e| text(e, "id") == parts[2] && text(e, "type") == parts[1])
}
pub(crate) fn effect_name(clip: &Value, effect: &Value) -> Label {
    let effects = list(clip.get("effects").unwrap_or(&Value::Null));
    let same: Vec<_> = effects
        .iter()
        .filter(|e| e.get("type") == effect.get("type"))
        .collect();
    if same.len() > 1 {
        Label::Msg(
            Msg::new("vfxChannels.effectIndex")
                .with("name", name(effect))
                .with(
                    "index",
                    same.iter()
                        .position(|e| e.get("id") == effect.get("id"))
                        .unwrap_or(0)
                        + 1,
                ),
        )
    } else {
        name(effect)
    }
}
fn aim_label(params: &Value, frame: &Value, report: &Value) -> Label {
    let uid = num(params, "aimUid", 0.);
    if uid == 0. {
        return Label::key("vfxClipInspector.pointOnStage");
    }
    let object = list(frame.get("objects").unwrap_or(&Value::Null))
        .into_iter()
        .find(|o| num(o, "unique_id", 0.) == uid);
    let figure = object.and_then(|o| {
        list(report.get("figure_types").unwrap_or(&Value::Null))
            .into_iter()
            .find(|f| f.get("figure_type_id") == o.get("figure_type_id"))
    });
    let figure = figure
        .as_ref()
        .map(|f| text(f, "name"))
        .filter(|s| !s.is_empty())
        .map(Label::plain)
        .unwrap_or_else(|| Label::Msg(Msg::new("vfxChannels.figure").with("id", uid)));
    let handle = num(params, "aimHandle", 0.);
    let node = if handle == 0. {
        Msg::new("vfxChannels.origin")
    } else {
        Msg::new("vfxChannels.node").with("id", handle)
    };
    Label::Msg(
        Msg::new("vfxChannels.aimTarget")
            .with("figure", figure)
            .with("node", node),
    )
}
pub(crate) fn key_state(
    clip: &Value,
    property: &str,
    state: &State,
    tick: f64,
    locked: bool,
) -> KeyState {
    let keys = clip
        .get("keys")
        .and_then(|k| k.get(property))
        .map(list)
        .unwrap_or_default();
    KeyState {
        property: property.into(),
        animated: !keys.is_empty(),
        on_key: keys
            .iter()
            .any(|k| num(k, "tick", 0.) == local_time(clip, tick).floor()),
        selected: channels(clip, state) == [Id::from(property)],
        disabled: locked,
    }
}
pub(crate) fn channel_label(property: &str) -> Label {
    let parts: Vec<_> = property.split(':').collect();
    if parts.len() != 4 {
        return Label::plain(property);
    }
    if parts[3] == "enabled" {
        return Label::key("vfxChannels.enabled");
    }
    styk_eval::vfx::Kind::from_name(parts[1])
        .and_then(|k| styk_eval::vfx::ui::parameter(k, parts[3]))
        .map(|ui| message(ui, "labelKey", "vfxInspector.effects"))
        .unwrap_or_else(|| Label::plain(property))
}
fn channel_caption(clip: &Value, state: &State, selected: &[Id]) -> Label {
    if !state.channels.contains_key(text(clip, "id")) {
        return Label::key("vfxChannels.allKeys");
    }
    if selected.is_empty() {
        return Label::key("vfxChannels.noKeys");
    }
    let effects = list(clip.get("effects").unwrap_or(&Value::Null));
    if selected.len() == 1 {
        let parameter = channel_label(&selected[0]);
        if effects.len() > 1 {
            if let Some(effect) = effects
                .iter()
                .find(|e| Some(text(e, "id")) == selected[0].split(':').nth(2))
            {
                return Label::Msg(
                    Msg::new("vfxChannels.effectParameter")
                        .with("name", effect_name(clip, effect))
                        .with("parameter", parameter),
                );
            }
        }
        return parameter;
    }
    for effect in &effects {
        let channels: Vec<_> = clip
            .get("keys")
            .and_then(Value::as_obj)
            .into_iter()
            .flat_map(|o| o.iter())
            .filter(|(p, k)| {
                k.array_len().unwrap_or(0) > 0 && p.split(':').nth(2) == Some(text(effect, "id"))
            })
            .map(|(p, _)| p)
            .collect();
        if channels.len() == selected.len() && channels.iter().all(|p| selected.contains(p)) {
            return effect_name(clip, effect);
        }
    }
    Label::Msg(Msg::count("vfxChannels.values", selected.len() as f64))
}
pub(crate) fn key_navigation(
    clip: &Value,
    state: &State,
    tick: f64,
    locked: bool,
) -> Option<KeyNavigation> {
    let selected = channels(clip, state);
    let keys = clip.get("keys").and_then(Value::as_obj)?;
    if selected.is_empty() && keys.is_empty() {
        return None;
    }
    let time = local_time(clip, tick);
    let mut previous = None::<f64>;
    let mut next = None::<f64>;
    for prop in &selected {
        for key in keys.get(prop).map(list).unwrap_or_default() {
            let t = num(&key, "tick", 0.);
            if t < time {
                previous = Some(previous.map_or(t, |p| p.max(t)))
            } else if t > time {
                next = Some(next.map_or(t, |p| p.min(t)))
            }
        }
    }
    let selected_state = if selected.len() == 1 {
        Some(key_state(clip, &selected[0], state, tick, locked))
    } else {
        None
    };
    let easing = selected
        .first()
        .filter(|_| selected.len() == 1)
        .and_then(|prop| keys.get(prop))
        .map(list)
        .filter(|k| !k.is_empty())
        .and_then(|keys| {
            keys.iter()
                .rev()
                .find(|k| num(k, "tick", 0.) <= time)
                .or_else(|| keys.first())
                .map(|k| easing(text(k, "interpolation")))
        });
    let discrete = selected
        .first()
        .and_then(|p| {
            let parts: Vec<_> = p.split(':').collect();
            if parts.len() != 4 {
                return None;
            }
            Some(
                parts[3] == "enabled"
                    || styk_eval::vfx::Kind::from_name(parts[1])
                        .and_then(|k| k.param(parts[3]).map(|i| k.specs()[i].kind.discrete()))
                        .unwrap_or(false),
            )
        })
        .unwrap_or(false);
    Some(KeyNavigation {
        popup: crate::vfx::PopupKind::Channels(text(clip, "id").into()),
        clip: text(clip, "id").into(),
        label: channel_caption(clip, state, &selected),
        previous: previous.map(|t| (t + num(clip, "start", 0.) - num(clip, "offset", 0.)).max(0.)),
        next: next.map(|t| (t + num(clip, "start", 0.) - num(clip, "offset", 0.)).max(0.)),
        selected: selected_state,
        easing,
        easings: [
            (Easing::Linear, "keyframeEasing.linear"),
            (Easing::Auto, "keyframeEasing.auto"),
            (Easing::EaseIn, "keyframeEasing.easeIn"),
            (Easing::EaseOut, "keyframeEasing.easeOut"),
            (Easing::Constant, "keyframeEasing.constant"),
        ]
        .into_iter()
        .filter(|(value, _)| !discrete || *value == Easing::Constant)
        .map(|(value, key)| OptionRow {
            value,
            label: Label::key(key),
            disabled: false,
        })
        .collect(),
        disabled: locked,
    })
}
pub(crate) fn easing(value: &str) -> Easing {
    match value {
        "auto" => Easing::Auto,
        "ease-in" => Easing::EaseIn,
        "ease-out" => Easing::EaseOut,
        "constant" => Easing::Constant,
        _ => Easing::Linear,
    }
}
pub(crate) fn easing_name(value: Easing) -> &'static str {
    match value {
        Easing::Auto => "auto",
        Easing::EaseIn => "ease-in",
        Easing::EaseOut => "ease-out",
        Easing::Constant => "constant",
        Easing::Linear => "linear",
    }
}

pub(crate) fn paint(value: &Value) -> Paint {
    let raw = if let Some(rgb) = value.as_f64() {
        let rgb = rgb as u32;
        object([
            ("type", Value::str("solid")),
            ("angle", Value::Num(0.)),
            (
                "stops",
                Value::array(vec![object([
                    ("offset", Value::Num(0.)),
                    (
                        "color",
                        Value::array(
                            [(rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255]
                                .into_iter()
                                .map(|n| Value::Num(f64::from(n)))
                                .collect(),
                        ),
                    ),
                    ("opacity", Value::Num(1.)),
                ])]),
            ),
        ])
    } else {
        value.clone()
    };
    let stops = list(raw.get("stops").unwrap_or(&Value::Null))
        .iter()
        .map(|s| PaintStop {
            offset: num(s, "offset", 0.),
            color: [0, 1, 2].map(|i| {
                s.get("color")
                    .and_then(|c| c.item(i))
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.)
                    .round()
                    .clamp(0., 255.) as u8
            }),
            opacity: num(s, "opacity", 1.),
        })
        .collect::<Vec<_>>();
    let caption = if text(&raw, "type") == "solid" {
        let rgb = stops.first().map(|s| s.color).unwrap_or([0; 3]);
        Label::plain(format!(
            "{:02X}{:02X}{:02X}{}",
            rgb[0],
            rgb[1],
            rgb[2],
            stops
                .first()
                .filter(|s| s.opacity < 1.)
                .map(|s| format!(" \u{b7} {}%", (s.opacity * 100. + 0.5).floor()))
                .unwrap_or_default()
        ))
    } else {
        Label::key("vfxInspector.gradient")
    };
    Paint {
        json: styk_doc::json::to_string(value).into(),
        kind: text(&raw, "type").into(),
        stops,
        caption,
    }
}
fn numeric(
    row: &Row,
    property: Property,
    label: &'static str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    precision: usize,
    unit: &'static str,
    slider: bool,
) -> Field {
    let binding = Binding {
        row: row.id.clone(),
        property,
    };
    Field {
        focus: focus(&binding, InputRole::Text, Some(crate::field::Role::Number)),
        scrub_focus: focus((&binding, "scrub"), InputRole::None, None),
        slider_focus: focus((&binding, "slider"), InputRole::None, None),
        key_focus: focus((&binding, "key"), InputRole::None, None),
        popup: None,
        binding,
        label: Label::key(label),
        description: None,
        advanced: false,
        disabled: row.locked,
        control: Control::Number(Number {
            value,
            min,
            max,
            step,
            precision,
            unit,
            slider,
            draft: None,
        }),
        key: None,
    }
}
fn fields(row: &Row, effect: &Value, state: &State, tick: f64) -> Vec<Field> {
    let Some(kind) = row.kind() else {
        return Vec::new();
    };
    let params = effect.get("params").unwrap_or(&Value::Null);
    let mut fields = Vec::new();
    for spec in kind.specs() {
        let Some(ui) = styk_eval::vfx::ui::parameter(kind, spec.name) else {
            continue;
        };
        if row.clip.is_some()
            && (flag(ui, "hidden", false)
                || flag(ui, "sceneOnly", false) && row.target != Target::Scene)
        {
            continue;
        }
        if ui.get("when").and_then(Value::as_obj).is_some_and(|when| {
            when.iter()
                .any(|(param, values)| !list(values).iter().any(|v| Some(v) == params.get(param)))
        }) {
            continue;
        }
        let binding = Binding {
            row: row.id.clone(),
            property: Property::Parameter(spec.name.into()),
        };
        let value = params
            .get(spec.name)
            .cloned()
            .unwrap_or(Value::Num(spec.default));
        let unit = ui.get("unit").and_then(Value::as_str).unwrap_or("");
        let factor = if unit == "%" { 100. } else { 1. };
        use styk_eval::vfx::ParamKind;
        let (control, role, field) = match spec.kind {
            ParamKind::Color => (Control::Paint(paint(&value)), InputRole::None, None),
            ParamKind::Toggle => (Control::Toggle(value.truthy()), InputRole::Checkbox, None),
            ParamKind::Choice => {
                let options = list(ui.get("options").unwrap_or(&Value::Null))
                    .iter()
                    .enumerate()
                    .map(|(i, name)| OptionRow {
                        value: i as f64,
                        label: ui
                            .get("optionKeys")
                            .and_then(|keys| keys.item(i))
                            .and_then(|v| v.as_str().map(|s| Label::Msg(Msg::owned(s.to_owned()))))
                            .unwrap_or_else(|| Label::plain(name.as_str().unwrap_or(""))),
                        disabled: false,
                    })
                    .collect();
                (
                    Control::Choice {
                        value: value.as_f64().unwrap_or(spec.default),
                        options,
                    },
                    InputRole::Select,
                    None,
                )
            }
            _ => (
                Control::Number(Number {
                    value: value.as_f64().unwrap_or(spec.default) * factor,
                    min: spec.min * factor,
                    max: spec.max * factor,
                    step: num(ui, "step", 1.) * factor,
                    precision: if spec.kind.discrete() { 0 } else { 2 },
                    unit,
                    slider: !spec.kind.discrete() && (spec.max - spec.min) * factor <= 10000.,
                    draft: None,
                }),
                InputRole::Text,
                Some(crate::field::Role::Number),
            ),
        };
        let key = row.clip.as_ref().and_then(|clip| {
            property(row, &binding).map(|p| key_state(clip, &p, state, tick, row.locked))
        });
        fields.push(Field {
            scrub_focus: focus((&binding, "scrub"), InputRole::None, None),
            slider_focus: focus((&binding, "slider"), InputRole::None, None),
            key_focus: focus((&binding, "key"), InputRole::None, None),
            popup: matches!(&control, Control::Paint(_))
                .then(|| crate::vfx::PopupKind::Paint(binding.clone())),
            focus: focus(&binding, role, field),
            binding,
            label: message(ui, "labelKey", "vfxInspector.effects"),
            description: ui
                .get("descriptionKey")
                .and_then(Value::as_str)
                .map(Msg::new),
            advanced: flag(ui, "advanced", false)
                || (spec.name == "effectStrength"
                    && row.stack.array_len().unwrap_or(0) > 1
                    && row.clip.is_some()),
            disabled: row.locked,
            control,
            key,
        });
    }
    if row.clip.is_some() {
        fields.sort_by_key(|f| f.binding.property == Property::Parameter("effectStrength".into()));
    } else if kind.name() == "shadow" {
        let x = num(params, "offsetX", 0.);
        let y = num(params, "offsetY", 0.);
        fields.push(numeric(
            row,
            Property::ShadowAngle,
            "vfxInspector.angle",
            styk_math::atan2(y, x) * 180. / std::f64::consts::PI,
            -180.,
            180.,
            1.,
            2,
            "°",
            true,
        ));
        fields.push(numeric(
            row,
            Property::ShadowDistance,
            "vfxInspector.distance",
            styk_math::hypot(x, y),
            0.,
            256.,
            1.,
            2,
            "px",
            true,
        ));
    }
    fields
}
pub(crate) fn row_actions(row: &Row) -> Vec<Action> {
    use CommandId::*;
    let p = Payload::Row(row.id.clone());
    let locked = row.locked;
    let mut out = vec![action(
        VfxEnable,
        p.clone(),
        "vfxClipControls.enabled",
        locked,
    )];
    let enabled = if matches!(row.id, RowId::Clip(_)) {
        row.clip
            .as_ref()
            .is_none_or(|clip| flag(clip, "enabled", true))
    } else {
        flag(&row.sampled, "enabled", true)
    };
    if let Some(eye) = out.first_mut() {
        eye.icon = Some(if enabled { "eye" } else { "eye-off" });
        eye.pressed = Some(!enabled);
        eye.label = if matches!(row.id, RowId::Clip(_)) {
            Msg::new(if enabled {
                "vfxClipInspector.disableClip"
            } else {
                "vfxClipInspector.enableClip"
            })
        } else {
            Msg::new("vfxChannels.toggleEffect")
                .with(
                    "action",
                    Msg::new(if enabled {
                        "vfxInspector.disable"
                    } else {
                        "vfxInspector.enable"
                    }),
                )
                .with("name", name(&row.effect))
        };
    }
    if !matches!(row.id, RowId::Member { .. }) {
        out.extend([
            action(VfxCopy, p.clone(), "vfxInspector.copyEffect", false),
            action(VfxDuplicate, p.clone(), "common.duplicate", locked),
        ]);
        if row.clip.is_none() {
            out.push(action(VfxReset, p.clone(), "common.reset", locked));
        }
    }
    if matches!(row.id, RowId::Clip(_)) {
        out.extend([
            action(VfxRename, p.clone(), "vfxClipInspector.rename", locked),
            action(
                VfxCombine,
                p.clone(),
                "vfxClipInspector.addToGroup",
                locked || row.stack.array_len().unwrap_or(0) >= 16,
            ),
            action(
                VfxSavePreset,
                p.clone(),
                "vfxClipInspector.saveAsPreset",
                false,
            ),
        ]);
    }
    if row.kind().is_some_and(styk_eval::vfx::Kind::is_generator) && row.clip.is_some() {
        out.push(action(
            VfxShuffle,
            p.clone(),
            "vfxClipInspector.shuffle",
            locked,
        ));
    }
    out.extend([
        action(
            VfxMoveUp,
            p.clone(),
            "vfxClipControls.moveUp",
            locked || row.index == 0,
        ),
        action(
            VfxMoveDown,
            p.clone(),
            "vfxClipControls.moveDown",
            locked || row.index + 1 >= row.count,
        ),
        action(VfxDelete, p, "vfxClipControls.remove", locked),
    ]);
    if let Some(combine) = out.iter_mut().find(|a| a.command == VfxCombine) {
        let group = row.stack.array_len().unwrap_or(0) > 1;
        combine.label = Msg::new(if group {
            "vfxClipInspector.addToGroup"
        } else {
            "vfxClipInspector.combineWithAnotherEffect"
        });
        combine.icon = Some(if group { "plus" } else { "combine" });
    }
    out.push(action(
        VfxMenu,
        Payload::Row(row.id.clone()),
        match row.id {
            RowId::Clip(_) => "vfxClipInspector.effectClipActions",
            RowId::Member { .. } => "vfxClipInspector.effectActions",
            RowId::Legacy { .. } => "vfxInspector.actions",
        },
        row.locked && matches!(row.id, RowId::Member { .. }),
    ));
    if matches!(row.id, RowId::Legacy { .. }) {
        if let Some(menu) = out.last_mut() {
            menu.label = menu.label.clone().with("name", name(&row.effect));
        }
    }
    out
}
/// Menus differ from the row's inline controls. Keep today's groups and order here.
pub(crate) fn row_menu(row: &Row) -> Vec<Action> {
    use CommandId::*;
    let mut out = Vec::new();
    let mut add = |id, key, disabled, separator| {
        let mut a = action(id, Payload::Row(row.id.clone()), key, disabled);
        a.separator_before = separator;
        out.push(a);
    };
    match &row.id {
        RowId::Clip(_) => {
            add(VfxRename, "vfxClipInspector.rename", row.locked, false);
            add(
                VfxCombine,
                if row.stack.array_len().unwrap_or(0) > 1 {
                    "vfxClipInspector.addEffectToGroup"
                } else {
                    "vfxClipInspector.combineWithAnotherEffect2"
                },
                row.locked || row.stack.array_len().unwrap_or(0) >= 16,
                false,
            );
            add(
                VfxMoveUp,
                "vfxClipInspector.moveUp",
                row.locked || row.index == 0,
                true,
            );
            add(
                VfxMoveDown,
                "vfxClipInspector.moveDown",
                row.locked || row.index + 1 >= row.count,
                false,
            );
            add(VfxSavePreset, "vfxClipInspector.saveAsPreset2", false, true);
            add(VfxCopy, "vfxClipInspector.copyAnimation", false, true);
            add(VfxDuplicate, "common.duplicate", row.locked, false);
            add(VfxDelete, "common.delete", row.locked, true);
        }
        RowId::Member { .. } => {
            add(VfxEnable, "vfxClipControls.enabled", row.locked, false);
            if row.index > 0 {
                add(VfxMoveUp, "vfxClipControls.moveUp", row.locked, true);
            }
            if row.index + 1 < row.count {
                add(
                    VfxMoveDown,
                    "vfxClipControls.moveDown",
                    row.locked,
                    row.index == 0,
                );
            }
            add(VfxDelete, "vfxClipControls.remove", row.locked, true);
            if let Some(a) = out.first_mut() {
                a.pressed = Some(flag(&row.sampled, "enabled", true));
            }
        }
        RowId::Legacy { .. } => {
            add(
                VfxMoveUp,
                "vfxInspector.moveUp",
                row.locked || row.index == 0,
                false,
            );
            add(
                VfxMoveDown,
                "vfxInspector.moveDown",
                row.locked || row.index + 1 >= row.count,
                false,
            );
            add(VfxCopy, "vfxInspector.copyEffect", false, true);
            add(
                VfxDuplicate,
                "common.duplicate",
                row.locked || row.count >= 16,
                false,
            );
            add(VfxReset, "common.reset", row.locked, true);
            add(VfxDelete, "common.remove", row.locked, false);
        }
    }
    // Popup slots are separate from the visible row's inline controls.
    for (index, a) in out.iter_mut().enumerate() {
        a.focus.id = super::super::focus::menu_action(index);
    }
    out
}
pub(crate) fn effect_row(
    row: &Row,
    state: &State,
    tick: f64,
    frame: &Value,
    report: &Value,
    data: &mut HashMap<RowId, Row>,
) -> EffectRow {
    #[cfg(feature = "testing")]
    super::super::testing::row_model();
    data.insert(row.id.clone(), row.clone());
    let kind = row.kind();
    let ui = kind.map(styk_eval::vfx::ui::effect);
    let selected = state.selected.as_ref() == Some(&row.id)
        || matches!(row.id, RowId::Clip(_))
            && clip_id(&row.id).is_some_and(|id| selected_clip(&state.selected, id));
    let expanded = if let RowId::Member { clip, .. } = &row.id {
        !state.closed.contains(&row.id)
            && (selected
                || state.open.contains(&row.id)
                || row.index == 0 && state.selected == Some(RowId::Clip(clip.clone())))
    } else {
        selected || state.open.contains(&row.id)
    };
    let group = matches!(row.id, RowId::Clip(_)) && row.stack.array_len().unwrap_or(0) > 1;
    let sampled = if matches!(row.id, RowId::Clip(_)) {
        row.sampled.item(0).unwrap_or(row.effect.clone())
    } else {
        row.sampled.clone()
    };
    let mut fields = if expanded && !group {
        fields(row, &sampled, state, tick)
    } else {
        Vec::new()
    };
    let mut members = Vec::new();
    let mut timing = None;
    if let Some(clip) = &row.clip {
        if matches!(row.id, RowId::Clip(_)) {
            if expanded {
                if group || num(clip, "strength", 1.) != 1. {
                    fields.push(numeric(
                        row,
                        Property::Strength,
                        "vfxClipControls.strength",
                        num(clip, "strength", 1.) * 100.,
                        0.,
                        100.,
                        1.,
                        2,
                        "%",
                        true,
                    ));
                }
                let duration = clip.get("duration").and_then(Value::as_f64);
                timing = Some(Timing {
                    whole_animation: duration.is_none(),
                    start: duration.map(|d| {
                        numeric(
                            row,
                            Property::Start,
                            "vfxClipInspector.start",
                            num(clip, "start", 0.) + 1.,
                            1.,
                            10000001. - d,
                            1.,
                            0,
                            "",
                            false,
                        )
                    }),
                    duration: duration.map(|d| {
                        numeric(
                            row,
                            Property::Duration,
                            "vfxClipInspector.duration",
                            d,
                            1.,
                            10000000. - num(clip, "start", 0.),
                            1.,
                            0,
                            "",
                            false,
                        )
                    }),
                });
            }
            for (index, effect) in list(&row.stack).into_iter().enumerate() {
                let member = Row {
                    id: RowId::Member {
                        clip: text(clip, "id").into(),
                        effect: text(&effect, "id").into(),
                    },
                    effect,
                    sampled: row.sampled.item(index).unwrap_or(Value::Null),
                    index,
                    count: row.stack.array_len().unwrap_or(0),
                    ..row.clone()
                };
                if group && expanded {
                    members.push(effect_row(&member, state, tick, frame, report, data));
                } else {
                    data.insert(member.id.clone(), member);
                }
            }
        }
    }
    let aim = if !group && kind.is_some_and(|k| k.name() == "beam") && row.clip.is_some() {
        Some(Aim {
            pick_focus: focus((&row.id, "aim-pick"), InputRole::None, None),
            clear_focus: focus((&row.id, "aim-clear"), InputRole::None, None),
            row: row.id.clone(),
            label: aim_label(sampled.get("params").unwrap_or(&Value::Null), frame, report),
            picking: false,
            can_clear: sampled
                .get("params")
                .is_some_and(|p| num(p, "aimUid", 0.) != 0.),
            disabled: row.locked,
        })
    } else {
        None
    };
    EffectRow {
        id: row.id.clone(),
        name: row
            .clip
            .as_ref()
            .filter(|_| matches!(row.id, RowId::Clip(_)))
            .map(|c| text(c, "name"))
            .filter(|s| !s.is_empty())
            .map(Label::plain)
            .unwrap_or_else(|| {
                row.clip
                    .as_ref()
                    .filter(|_| matches!(row.id, RowId::Member { .. }))
                    .map_or_else(|| name(&row.effect), |clip| effect_name(clip, &row.effect))
            }),
        icon: if group {
            "effects"
        } else {
            ui.and_then(|u| u.get("icon"))
                .and_then(Value::as_str)
                .unwrap_or("effects")
        },
        category: if group {
            Label::key("vfxCatalog.category.looks")
        } else {
            ui.map(|u| message(u, "categoryKey", "vfxInspector.effects"))
                .unwrap_or_else(|| Label::key("vfxInspector.effects"))
        },
        owner: owner_name(&row.target, frame, report),
        enabled: row
            .clip
            .as_ref()
            .filter(|_| matches!(row.id, RowId::Clip(_)))
            .map_or_else(
                || flag(&sampled, "enabled", true),
                |c| flag(c, "enabled", true),
            ),
        selected,
        expanded,
        locked: row.locked,
        range: row
            .clip
            .as_ref()
            .filter(|_| matches!(row.id, RowId::Clip(_)))
            .and_then(|c| {
                c.get("duration").and_then(Value::as_f64).map(|d| {
                    Label::Msg(
                        Msg::new("vfxClipInspector.playsOnFrames")
                            .with("value", num(c, "start", 0.) + 1.)
                            .with("value2", num(c, "start", 0.) + d),
                    )
                })
            }),
        actions: row_actions(row),
        fields,
        advanced_open: state.advanced.contains(&row.id),
        members,
        timing,
        rename: None,
        aim,
        focus: focus(&row.id, InputRole::None, None),
        rename_focus: focus(
            (&row.id, "rename"),
            InputRole::Text,
            Some(crate::field::Role::SingleLine),
        ),
        drag_focus: focus((&row.id, "drag"), InputRole::None, None),
        can_reorder: !row.locked && !matches!(row.id, RowId::Clip(_)),
    }
}
