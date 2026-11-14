//! Ordered session operands. The session owns validation, mutations, undo and no-op detection.
use super::{
    contexts::{self, Ready, Row, list, num, object, target_value, text},
    draws,
    model::*,
};
use crate::{commands::CommandId, i18n::Msg};
use styk_doc::{Obj, Value};
use styk_services::random::Kind;

#[derive(Clone, Debug)]
pub(crate) struct Call {
    pub method: &'static str,
    pub args: Vec<Value>,
    pub kinds: Vec<Kind>,
    pub select: bool,
}
impl Call {
    pub fn new(method: &'static str, args: impl Into<Vec<Value>>) -> Self {
        Self {
            method,
            args: args.into(),
            kinds: Vec::new(),
            select: false,
        }
    }
    fn created(method: &'static str, args: Vec<Value>, effects: &[Value]) -> Self {
        Self {
            method,
            args,
            kinds: draws::required(method, effects),
            select: method != "addVfxGroupEffect",
        }
    }
}
pub(crate) fn missing() -> Msg {
    Msg::new("errors.editorVfx.theEffectNoLongerExists")
}
pub(crate) fn field_name(property: &Property) -> Option<&'static str> {
    Some(match property {
        Property::Strength => "strength",
        Property::Start => "start",
        Property::Duration => "duration",
        Property::FadeIn => "fadeIn",
        Property::FadeOut => "fadeOut",
        Property::Offset => "offset",
        _ => return None,
    })
}
pub(crate) fn values(row: &Row, patch: Value) -> Call {
    if let Some(clip) = &row.clip {
        Call::new(
            "setVfxClipParameters",
            vec![
                clip.get("id").cloned().unwrap_or(Value::Null),
                Value::str(row.effect_id()),
                patch,
            ],
        )
    } else {
        Call::new("previewAnimationEdit", vec![stack_patch(row, &patch)])
    }
}
pub(crate) fn stack_patch(row: &Row, patch: &Value) -> Value {
    Value::array(
        list(&row.stack)
            .into_iter()
            .map(|mut effect| {
                if text(&effect, "id") == row.effect_id() {
                    let mut params = row
                        .sampled
                        .get("params")
                        .and_then(Value::as_obj)
                        .cloned()
                        .unwrap_or_default();
                    if let Some(patch) = patch.as_obj() {
                        for (k, v) in patch.iter() {
                            params.set(k, v.clone());
                        }
                    }
                    if let Some(fields) = effect.make_obj() {
                        fields.set("version", Value::Num(2.));
                        fields.set("params", Value::object(params));
                    }
                }
                effect
            })
            .collect(),
    )
}
pub(crate) fn number(row: &Row, binding: &Binding, display: f64) -> Call {
    if let Some(field) = field_name(&binding.property) {
        let factor = if field == "strength" { 100. } else { 1. };
        let offset = if field == "start" { 1. } else { 0. };
        return Call::new(
            "setVfxClip",
            vec![
                Value::str(contexts::clip_id(&row.id).unwrap_or("")),
                object([(field, Value::Num(display / factor - offset))]),
            ],
        );
    }
    if let Property::Parameter(param) = &binding.property {
        let factor = row
            .kind()
            .and_then(|k| styk_eval::vfx::ui::parameter(k, param))
            .filter(|ui| text(ui, "unit") == "%")
            .map_or(1., |_| 100.);
        return if row.clip.is_some() {
            Call::new(
                "setVfxClipParameter",
                vec![
                    Value::str(contexts::clip_id(&row.id).unwrap_or("")),
                    Value::str(row.effect_id()),
                    Value::str(param),
                    Value::Num(display / factor),
                ],
            )
        } else {
            Call::new("previewAnimationEdit", vec![Value::Num(display / factor)])
        };
    }
    let params = row.sampled.get("params").unwrap_or(&Value::Null);
    let x = num(params, "offsetX", 0.);
    let y = num(params, "offsetY", 0.);
    let angle = if binding.property == Property::ShadowAngle {
        display * std::f64::consts::PI / 180.
    } else {
        styk_math::atan2(y, x)
    };
    let distance = if binding.property == Property::ShadowDistance {
        display
    } else {
        styk_math::hypot(x, y)
    };
    values(
        row,
        object([
            (
                "offsetX",
                Value::Num((styk_math::cos(angle) * distance).clamp(-256., 256.)),
            ),
            (
                "offsetY",
                Value::Num((styk_math::sin(angle) * distance).clamp(-256., 256.)),
            ),
        ]),
    )
}
pub(crate) fn begin(row: &Row, binding: Option<&Binding>) -> Call {
    if row.clip.is_some() {
        Call::new("beginVfxClipEdit", vec![])
    } else {
        let property = binding
            .and_then(|b| contexts::property(row, b))
            .unwrap_or_else(|| "vfxStack".into());
        Call::new(
            "beginAnimationEdit",
            vec![
                target_value(&row.target),
                Value::str(&property),
                object([("exactTarget", Value::Bool(true))]),
            ],
        )
    }
}
pub(crate) fn settle(row: &Row, commit: bool) -> Call {
    Call::new(
        match (row.clip.is_some(), commit) {
            (true, true) => "commitVfxClipEdit",
            (true, false) => "cancelVfxClipEdit",
            (false, true) => "commitAnimationEdit",
            (false, false) => "cancelAnimationEdit",
        },
        vec![],
    )
}
pub(crate) fn binding(row: &Row, binding: &Binding, value: Value) -> Result<Call, Msg> {
    if row.locked {
        return Err(Msg::new(
            "errors.editorVfx.unlockThisLayerBeforeEditingEffects",
        ));
    }
    let Property::Parameter(param) = &binding.property else {
        return Err(missing());
    };
    if let Some(clip) = &row.clip {
        // A style preset's dependent parameters are one authored patch, in the same order as today.
        let applies = row
            .kind()
            .and_then(|k| styk_eval::vfx::ui::parameter(k, param))
            .and_then(|ui| ui.get("applies"))
            .and_then(|all| value.as_f64().and_then(|n| all.item(n as usize)));
        if let Some(applies) = applies.and_then(|v| v.as_obj().cloned()) {
            let mut patch = Obj::new();
            patch.set(param, value);
            for (k, v) in applies.iter() {
                patch.set(k, v.clone());
            }
            return Ok(values(row, Value::object(patch)));
        }
        Ok(Call::new(
            "setVfxClipParameter",
            vec![
                clip.get("id").cloned().unwrap_or(Value::Null),
                Value::str(row.effect_id()),
                Value::str(param),
                value,
            ],
        ))
    } else {
        Ok(Call::new(
            "setVfxParameter",
            vec![
                target_value(&row.target),
                Value::str(row.effect_id()),
                Value::str(param),
                value,
            ],
        ))
    }
}
pub(crate) fn add(
    ready: &Ready,
    id: &CatalogueId,
    combine: Option<&str>,
    preset: Option<Value>,
    scope: Scope,
) -> Result<Vec<Call>, Msg> {
    if ready.model.locked {
        return Err(Msg::new(
            "errors.editorVfx.unlockThisLayerBeforeEditingEffects",
        ));
    }
    let (method, value, effects) = match id {
        CatalogueId::Effect(kind) => {
            let effect = object([("type", Value::str(kind)), ("params", object([]))]);
            ("addVfxClip", Value::str(kind), vec![effect])
        }
        CatalogueId::Builtin(id) => {
            let definitions = styk_edit::vfx::presets().get(id).ok_or_else(missing)?;
            let effects = list(definitions)
                .iter()
                .map(|d| {
                    object([
                        ("type", d.item(0).unwrap_or(Value::Null)),
                        ("params", d.item(1).unwrap_or_else(|| object([]))),
                    ])
                })
                .collect();
            ("addVfxGroup", Value::str(id), effects)
        }
        CatalogueId::User(_) => {
            let preset = preset.ok_or_else(missing)?;
            let effects = list(preset.get("effects").unwrap_or(&Value::Null));
            ("addVfxUserPreset", preset, effects)
        }
    };
    if let Some(clip) = combine {
        if let CatalogueId::Effect(kind) = id {
            return Ok(vec![Call::created(
                "addVfxGroupEffect",
                vec![Value::str(clip), Value::str(kind)],
                &effects,
            )]);
        }
        return Err(missing());
    }
    Ok(ready
        .targets
        .iter()
        .map(|target| {
            Call::created(
                method,
                vec![
                    target_value(target),
                    value.clone(),
                    object([("includeAttached", Value::Bool(scope == Scope::Connected))]),
                ],
                &effects,
            )
        })
        .collect())
}
pub(crate) fn action(row: &Row, id: CommandId, index: Option<usize>) -> Result<Vec<Call>, Msg> {
    if row.locked && id != CommandId::VfxCopy {
        return Err(Msg::new(
            "errors.editorVfx.unlockThisLayerBeforeEditingEffects",
        ));
    }
    use CommandId::*;
    let effect = Value::str(row.effect_id());
    let target = target_value(&row.target);
    let calls = if let Some(clip) = &row.clip {
        let clip_id = clip.get("id").cloned().unwrap_or(Value::Null);
        match id {
            VfxDelete if matches!(row.id, RowId::Member { .. }) => {
                let effects = list(&row.stack)
                    .into_iter()
                    .filter(|e| text(e, "id") != row.effect_id())
                    .collect();
                let mut keys = clip
                    .get("keys")
                    .and_then(Value::as_obj)
                    .cloned()
                    .unwrap_or_default();
                for key in keys.keys().cloned().collect::<Vec<_>>() {
                    if key.split(':').nth(2) == Some(row.effect_id()) {
                        keys.remove(&key);
                    }
                }
                vec![Call::new(
                    "setVfxClip",
                    vec![
                        clip_id,
                        object([
                            ("effects", Value::array(effects)),
                            ("keys", Value::object(keys)),
                        ]),
                    ],
                )]
            }
            VfxDelete => vec![Call::new("deleteVfxClip", vec![clip_id])],
            VfxCopy => vec![Call::new("copyVfxClip", vec![clip_id])],
            VfxDuplicate => vec![Call::created(
                "duplicateVfxClip",
                vec![clip_id],
                &list(&row.stack),
            )],
            VfxEnable if matches!(row.id, RowId::Clip(_)) => vec![Call::new(
                "setVfxClip",
                vec![
                    clip_id,
                    object([(
                        "enabled",
                        Value::Bool(!contexts::flag(clip, "enabled", true)),
                    )]),
                ],
            )],
            VfxEnable => vec![Call::new(
                "setVfxClipParameter",
                vec![
                    clip_id,
                    effect,
                    Value::str("enabled"),
                    Value::Num(if contexts::flag(&row.sampled, "enabled", true) {
                        0.
                    } else {
                        1.
                    }),
                ],
            )],
            VfxMoveUp | VfxMoveDown | VfxReorder => {
                let direction = if id == VfxMoveUp { -1. } else { 1. };
                if matches!(row.id, RowId::Member { .. }) {
                    let at = index.map_or(row.index as f64 + direction, |n| n as f64);
                    vec![Call::new(
                        "reorderVfxGroupEffect",
                        vec![clip_id, effect, Value::Num(at)],
                    )]
                } else {
                    vec![Call::new(
                        "moveVfxClipOrder",
                        vec![
                            clip_id,
                            Value::Num(index.map_or(direction, |n| n as f64 - row.index as f64)),
                        ],
                    )]
                }
            }
            _ => return Err(missing()),
        }
    } else {
        match id {
            VfxDelete => vec![Call::new("removeVfx", vec![target, effect])],
            VfxReset => vec![Call::new("resetVfx", vec![target, effect])],
            VfxDuplicate => vec![Call::created(
                "duplicateVfx",
                vec![target, effect],
                std::slice::from_ref(&row.effect),
            )],
            VfxEnable => vec![Call::new(
                "setVfxParameter",
                vec![
                    target,
                    effect,
                    Value::str("enabled"),
                    Value::Num(if contexts::flag(&row.sampled, "enabled", true) {
                        0.
                    } else {
                        1.
                    }),
                ],
            )],
            VfxMoveUp | VfxMoveDown => vec![Call::new(
                "moveVfx",
                vec![
                    target,
                    effect,
                    Value::Num(if id == VfxMoveUp { -1. } else { 1. }),
                ],
            )],
            VfxReorder => vec![Call::new(
                "reorderVfx",
                vec![
                    target,
                    effect,
                    Value::Num(index.ok_or_else(missing)? as f64),
                ],
            )],
            _ => return Err(missing()),
        }
    };
    Ok(calls)
}
